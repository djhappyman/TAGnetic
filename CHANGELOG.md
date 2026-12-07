# Changelog

All notable changes to this project are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [1.5.6] - 2026-12-07

- **Agent Connections.** Set up an MCP client from Settings or the Agents
  popover. Saved agents have their own Copy setup confirmation and Refresh
  tools control. The popover shows which agent is working and where.
- **Open folder tools.** Agents can discover the Local and SSH folders open
  in TAGnetic, including appended folders. Each folder reports its available
  tools, and closing a folder warns about pending edits and active agent work.
- **Shared Staged view.** Agent tag, filename and embedded artwork proposals
  appear alongside desktop edits. Agents can resize embedded covers, including
  JPEGs, and stage the result for review. Apply writes the reviewed changes.
- **SSH agent support.** The bundled helper adds open folder tools and shared
  artwork staging. Agents can stage covers fetched from providers or prepared
  on the server. Incoming artwork updates appear while the current editor
  keeps focus. Agents can also stage release imports directly from a provider
  lookup, keeping the selected track mapping and disc totals. A single ordered
  request can stage tracks across overlapping SSH workspaces for one review.
- **SSH Apply and Undo.** Writable tracks can be updated on Linux servers
  when the SSH account can traverse parent folders above the music library
  with search-only permissions.

## [1.5.5] - 2026-12-07

- **SSH music libraries.** Browse remote folders in the normal workbench.
  TAGnetic reads and writes the original tracks on the server and keeps the
  staged edits and Undo history with that connection. The connection menu
  manages the bundled helper and can remember an SSH password in the system
  credential store.
- **Folder tabs.** Keep recursive folder views open within Local or an SSH
  connection. Use one Staged view for the connection, and switch between
  servers with their own colours and remembered folders.
- **Remote tools and playback.** Stream and seek recordings with visible
  buffering. Match releases, edit artwork, analyse duplicates or tempo, and
  use Audio Studio with the selected server's files.
- **SSH agent staging.** Pair an agent to a specific server and approved
  folder. It can read the library and prepare tags while you work elsewhere
  in TAGnetic. Review the proposed changes in Staged before Apply.
- **Faster SSH scans.** The first rows arrive promptly and larger compressed
  pages fill in the rest of the library as you work. The Inspector looks up
  shared artwork for the current selection on the server.

## [1.5.4] - 2026-12-02

- **Artwork optimiser.** Review space savings across selected tracks, with
  shared cover images grouped by album and disc. Resize embedded front covers
  or choose a target size, then stage the changes alongside your other edits.
- **Artwork format conversion.** Convert JPEG and PNG covers, choose a
  background for transparent artwork going to JPEG, and compare the original
  and converted image before staging. Apply and Undo use the existing history.
- **Command ribbon.** Artwork optimisation sits beside the other artwork
  commands. At narrow widths, the ribbon wraps whole groups to keep every
  command within reach.

## [1.5.3] - 2026-11-30

- **Join Studio.** Edit fades and crossfades directly on the waveform with
  adjustable curves. Detailed waveforms stay aligned when zooming, respond
  during the drag, and keep the viewport steady as edits settle. Click a join
  to audition it, or use its magnifier to switch between the join and overview.
- **Artwork.** The cover viewer opens and moves more smoothly. Undo and Redo
  restore the exact artwork set and refresh the editor after each operation.
- **Track list and dialogs.** Track numbers are right-aligned and show tagged
  totals in the same column. Dialog tabs and controls have quieter styling,
  column resize handles stay visible, and the folder field has a full-width
  focus outline.
- **Transformations.** Built-in presets are always visible with icons and
  alternating row shading. Toggling a preset keeps scroll position and focus.
  Opening a rule scrolls just enough to show it within the panel.

## [1.5.2] - 2026-11-29

- **Join Studio.** Arrange multiple recordings in the Audio Studio timeline.
  Reorder clips from the list or timeline, trim edges with snapping, or remove
  silence and selected audio. Cached waveforms stay visible and move with the
  clips as you drag.
- **Audition joins.** Preview crossfades and per-clip gain before applying
  them. Use the same EQ, Dynamics and Repair tools as Split Studio, then
  export one MP3 or FLAC recording with an optional companion CUE sheet.
- **Dedicated spectral repair tools.** Reduce, interpolate, de-click, de-hum,
  de-noise, de-rumble, de-plosive, de-ess, patch from a donor, or fade an edge.
  Target the entire track, start at the playhead, or work on a selection.
- **Preview and compare.** Hear the repaired signal, bypass the active tool, or
  listen to its changes in isolation. Apply stages a single undoable edit and
  redraws the spectrogram from the edited audio.
- **Noise and hum learning.** Capture noise from a selection or the playhead.
  Edit four frequency bands in the learned noise profile or shape it with tape
  hiss, low rumble, and ventilation presets. De-hum has 50 Hz and 60 Hz presets.
- **Recording overview.** Click or drag the playhead to seek, drag the visible
  range to pan, and resize its edges to zoom. Create or move a time selection
  from the overview. Undo and Redo are visible beside the waveform.
- **Live compressor.** Adjust threshold, ratio, timing, knee, and gain directly
  over the scrolling history. See gain reduction and stereo output while you
  listen. The graph scrolls smoothly between readings and fades on bypass.
- **Equaliser display.** Show a musical note ruler, snap frequencies to notes,
  and adjust the spectrum analyser's display range, tilt, and smoothing.
- **Close confirmation.** Confirm before closing Tagnetic from the main window.

## [1.5.1] - 2026-11-27

**Spectral Repair’s interaction and design have been rewritten.** The Repair
window now shares Split Studio’s EQ styling, with a recording overview at the
top and transport, live output meters and view controls along the bottom.

- Draw rectangle, time, frequency, brush or lasso selections. Stereo drags
  select both lanes by default. Hold Ctrl or Command to select just one channel.
- Audition the selected time and frequency region on a loop. Adjust the range
  while playing, or click within the selection to move the playhead.
- Inspect Left, Right, Both or Combined views, and switch between Original,
  Repaired and Removed audio. The spectrogram measures finer detail as you zoom
  into time or frequency.

More dedicated repair tools will follow in future releases.

## [1.5.0] - 2026-11-26

**Milestone 1.5 brings live audio restoration to Split Studio.** You can clean
up a recording, hear your changes as you work, and export treated tracks or
convert the whole recording. The equaliser is the centrepiece
of this milestone, with an editing workflow inspired by FabFilter Pro-Q.

### Added

- **Interactive equaliser.** Add, drag, select and edit multiple bands directly
  on the frequency graph. Use bells, shelves, cuts and notches, with adaptive Q
  and Stereo, Left, Right, Centre and Sides targeting. Hold a band to isolate
  it, or hover over the live spectrum and drag a peak down to create a cut.
- **Dynamic and spectral EQ.** Set a threshold, ratio and gain range for each
  dynamic band. Ordinary dynamics react across the band. Spectral dynamics
  react to individual frequencies, with the active cuts and boosts drawn
  directly on the combined EQ curve. Learn a threshold from a loop.
- **Audition and reuse settings.** Switch between EQ settings with level-matched
  A/B, bypass the treatment, match the tone of a reference recording, and save
  EQ presets or reuse a full treatment recipe on another recording.
- **Spectral repair and cleanup.** Select a time and frequency range in a
  zoomable spectrogram and turn it down. Clean up DC offset, rumble, mains hum,
  whistles and hiss. Adjust balance, stereo width, channel order or polarity
  when the two channels need different treatment.
- **Dynamics and level.** Control peaks with a compressor, reduce noise in
  quiet gaps, and set gain or a loudness target while monitoring the result.

### Changed

- The EQ has a live before-and-after spectrum, separate input and output meters,
  and dials for input gain, EQ strength and output gain. The solo highlight
  follows the selected band, with markers showing its range.
- EQ edits follow playback without interrupting ordinary adjustments. The
  spectrum and peak meters refresh more frequently during playback, with
  smoother movement between readings.
- Audio tools use dedicated windows that follow the app theme. They can stay
  open while you adjust cuts, audition loops and review your work.

### Fixed

- The EQ input meter measures the signal after the input gain dial, so it
  reflects the level actually feeding the EQ. Output peaks and clipping
  indicators report separately.
- The analyser continues updating during live EQ edits and reads short cached
  loops from the audio being played.
- The solo highlight stays centred on bell and notch bands on the logarithmic
  frequency axis, including when you adjust the width.

### Next

1.5 is ready for everyday audio editing. Spectral repair and compression are
the next areas of focus, with more precise controls and more powerful
restoration workflows planned on the way to 2.0.

## [1.4.14] - 2026-11-25

Tagnetic can now turn a long recording into a set of named, tagged tracks.
Open the editor from the command ribbon or the file table’s right-click menu.

### Added

- **Split recordings by ear, from a CUE sheet, or from a Discogs tracklist.**
  Add, move, merge and remove cuts, trim the start of a recording, save drafts,
  and export your edited cuts as a CUE sheet.
- **Waveform editor.** Scroll to zoom around the pointer, middle-drag to pan,
  or drag the overview to move through a long recording. Numbered track headers
  link cuts to the track list. Click a cut to hear it, or drag out a loop to
  check a transition. The brighter waveform contour follows the recorded
  energy. Stereo view shows the actual left and right channels on one scale.
- **Audio treatments.** Normalise the whole recording to keep the balance between
  tracks. Mix to mono or keep the cleaner channel. Reduce rumble or 50/60 Hz
  mains hum. Switch to **Hear original** to compare before export.
- **Fast splits, exact cuts and conversion.** Copy compatible MP3 or FLAC audio
  frames for fast splits, or re-encode for exact cuts and audio treatments.
  Convert whole recordings to MP3 or FLAC with the same export workflow.
- **Tag and name the whole set.** Edit artist and title in the track list, set
  shared album tags and cover art once, and build filenames and optional
  folders with tag chips and presets. Audition the reviewed output list.
- **Save beside the original, pick a folder, or replace with recovery.** Tagnetic
  verifies new files before replacing the source, updates the open library,
  and offers Undo backed by a recovery copy.

### Changed

- File commands, settings choices, switches and dropdowns use shared controls
  with consistent focus and keyboard behaviour.
- Tooltips follow the theme and dismiss on interaction and dialog close. The
  file table shows a delayed filename hint when the name is cut off.
- Field locks are available in Staged review, leaving more room for values in
  the main editor.

### Fixed

- Split MP3s start playing when double-clicked in the file table, including
  files with an empty opening block used for gapless timing.
- Waveform drags keep tracking the pointer outside the waveform. Zooming and
  selecting tracks keep the editing area stable.
- Updated the cookie and filesystem dependencies to versions with published fixes.

## [1.4.13] - 2026-11-22

### Added

- A floating Agents button shows connected clients, available model names and
  live job progress. Pause, resume, stop and reconnect from each agent row.
- Connect from the Agents popover. Hide agent rows while their sessions keep
  running and restore them from MCP connection settings.

### Changed

- Sorting animates visible file rows. Online browsing pauses background work
  while the sidebar is closed and retains previously loaded results.
- The file table follows TagScanner's default column order and visibility.
  Staged review includes changed fields even when their main-table columns
  are hidden.

### Fixed

- Drag selection stays responsive in large libraries.
- Repeated transformations use current staged data and show the resulting
  values in both Files and Staged.
- Updated the URL parser to address RustSec advisory RUSTSEC-2026-0592.

## [1.4.12] - 2026-11-22

### Changed

- Apply, Undo, Redo and source imports now report progress in a shared activity
  card in the workbench.
- File groups expand and collapse at the row boundary, with artwork aligned
  throughout the animation. Large-library selection and Online paging respond
  faster.

### Fixed

- Escape cancels the current inline draft after scrolling its row out of view
  while preserving other staged edits.
- Scrolling the Editor skips tracklist work in the hidden Online tab.

## [1.4.11] - 2026-11-20

### Added

- Provider-specific search field chips and reusable function-expression chips
  in pattern editors, with saved masks and a table-based mask builder.
- Inspector artwork lightbox that expands from its thumbnail and returns on
  close, while preserving zoom, pan and pending edits.

### Changed

- Rename tools use a clearer destination layout and shared placeholder pickers.
- Sidebar, surrounding controls and player resize together over a stable table;
  desktop toggles avoid redundant dock updates.
- Navigation highlights, selection counts, buttons, menus and tooltips share
  restrained feedback and respect reduced motion. Main tabs have no tooltips.
- Player styling separates artist/title and elapsed/total time, with slimmer
  seek and volume controls that preserve native keyboard behaviour.

### Fixed

- Selection-summary dismissal no longer flashes a zero or single-file count.
- Escape closes artwork preview without discarding a pending draft.
- Apply and Undo progress expose labelled, measured accessibility states.
- Cleared pattern editors no longer retain a hidden browser newline, and literal
  pattern text keeps its Mono font while chips use the interface font.
- New rename and mask-builder labels are available in every interface language.
- Virtual table updates retain their scroll position in WebKit.
- Animated dropdowns avoid WebKit resize-observer feedback errors.
- Update notices recognise the personal release tags used by this fork.

## [1.4.10] - 2026-11-19

### Added

- Independent Autonumber, Disc and Vinyl tabs with group resets, album disc
  resets and optional totals, calculated by Rust against current staged inputs.
- Reusable coloured tag chips and simpler Build a field / Extract fields controls.

### Fixed

- Linux native FLAC operations queue fairly across sessions and recognize
  completed work ahead, avoiding false busy refusals during progressing I/O.
  No-effect Undo refusals preserve retryable history.
- Windows metadata reads bypass retained snapshots while a data-writing handle
  remains open, where file timestamps may not yet reflect its changes.
- Switch, checkbox and radio styles follow the actual checked state.
- Numbering validation updates silently without flashing footer buttons.
- Numbering Write uses only the current action's validated fields; Stage Edits
  preserves unrelated changes and refuses stale selection, order or staged inputs.


### Added

- Native field recipes for formatting/copying tag values, removing selected
  fields and keeping an allowlist. Steps compile once and compose over current
  staged values through the existing plan, field-lock and Undo machinery.
- Explicit custom-field patterns such as `%custom:Venue%` in naming, extraction,
  reports and field formatting, while preserving existing placeholder errors.
- Saved native field rules available through MCP, with bounded pattern work,
  cancellation support in the native API and stale-plan checks.

### Changed

- Format values uses a single Rust preview call, preserves punctuation and line
  breaks, reads pending values and refuses late results after working edits change.
- Keep-only field recipes retain artwork by default. Artwork removal requires
  an explicit `COVER` or `PICTURE` removal selector.

## [1.4.9] - 2026-11-16

**Tagnetic 1.4.9**: clearer navigation, grouping and a faster fixed sidebar.

### Changed

- Tags, Online, Rename, Duplicates and Export sit beside the logo, with the
  flexible library search and search presets in the header.
- Common grouping choices have matching table icons and count chips. Folder
  labels omit the shared library prefix while retaining their full paths on hover.
- Files and Staged show their file counts; a floating selection summary handles
  multi-selection, hidden selections and the included Apply scope.
- Transformations joins the manual source tabs. Advanced fields live inside
  the animated More tags section, using the sidebar's existing scroll area.
- The sidebar uses a fixed 420px desktop width with collapse. Its rounded edge,
  address bar, selection summary and player animate while table geometry stays
  fixed. Scrollbars and keyboard navigation account for the covered area.
- Preview and Apply remain visible, disabled when there is no work; the staged
  summary stays pinned at the bottom. Redundant View and layout controls are removed.

### Fixed

- Sidebar collapse avoids repeated table-width updates and footer measurements.
  Overlay scrollbar geometry is read together before its styles are written.
- Table columns remain reachable beside the open sidebar, without reserving
  unnecessary scroll space when empty fill already covers the hidden area.

## [1.4.8] - 2026-11-16

**Tagnetic 1.4.8**: live field editing and smoother table scrolling.

### Changed

- Files, Staged and Inspector mirror edits immediately while retaining their
  existing cells, inputs, selection and scroll position. Leaving a field keeps
  its edit without requiring Enter; Apply remains the only file-write action.
- Native staging accepts small field intents and returns bounded deltas, with
  lazy artwork references, session checks and raw transformation inputs.
- Staged shows changed files and tag columns with clear saved/new values.
- Keyboard navigation follows the active row, with stronger cell contrast.
  The playing filename uses heavier text at its normal size.

### Fixed

- Scalar edits and selection changes no longer reload identical artwork, reset
  Inspector scrolling or pulse Apply through unnecessary preview work.
- Table scrolling isolates layout/paint, retains modest collections in place,
  keeps buffered virtual windows and avoids wholesale body replacement on jumps.
  Coalesced scroll resets cannot leave an empty viewport.
- Preset recomputation preserves raw inputs, safely retires earlier scopes and
  refuses expired transformation bases rather than compounding their results.

## [1.4.7] - 2026-11-16

**Tagnetic 1.4.7**: collaborative MCP control with live shared staging.

### Added

- Production MCP access for local agents through the installed executable, with
  separately paired clients, folder/action grants, revocation and Stop controls.
- Agent tools for files, online sources, artwork, tagging, numbering, renaming,
  moves, masks, transformations, presets, exports, analysis and history.
- One native shared stage reflected live in Files, Staged and the Inspector.
  Human field edits remain current while agents continue editing other fields.
- Scoped Apply resolves current working values and retains stable operation
  receipts, idempotent retries and guarded recovery. Provider credentials stay
  inside the desktop.

### Fixed

- Selecting tracks with staged edits retains the existing table rows instead
  of rebuilding the entire table and flashing.
- Automatic preview refreshes preserve the shared stage and its Inspector
  values after an agent finishes.
- Release imports use per-disc track totals; composed edits and artwork retain
  explicit desired values and image roles.

## [1.4.6] - 2026-11-15

**Tagnetic 1.4.6**: safer imports, native matching and ribbon Redo.

### Added

- Regular GitHub releases become Latest by default; prereleases require an
  explicit opt-in. Complete installer, checksum and provenance verification
  remains mandatory before publication.
- Project README with framed workspace/duplicate screenshots and a plain feature
  list, download formats and an overview of the staged editing workflow.

- Session-only Redo beside Undo in the command ribbon, with Ctrl/Cmd+Shift+Z,
  translated feedback, progress and guarded replay of tags, artwork and renames.
  New writes and incomplete Undo clear Redo; changed files are refused safely.
- Native release matching handles artist-prefixed filenames, dotted initials and
  small shared duration offsets. Match reorders selected files and checks the
  corresponding release tracks; conflicting import order requires confirmation.
- Legacy JavaScript undefined-name checks run in CI with a canary proving the
  lint configuration applies. Guarded-output CI uses a read-only repository token.
- Greek and Vietnamese glyphs in the optional condensed font, retaining pinned
  source verification, existing family identity and glyph metrics.

### Fixed

- Refuse APE writes with missing/misplaced headers or sizes overlapping WavPack
  audio blocks. Concrete tag reads use the same fallback ladder as file listing.
- Per-track imports leave unmatched selected files' tags and artwork untouched;
  explicit album-only imports continue to target the whole captured selection.
- Explicitly arranged file order survives refresh, Apply and Undo, including
  renamed paths. Redo refreshes native queries and preserves pending editor input.

## [1.4.5] - 2026-11-15

**Tagnetic Alpha 4** — native library search, duplicate review and a compact workspace.

### Added

- In-field search chips with delayed, case-insensitive metadata suggestions,
  coloured chip previews, editable all/any groups, exclusions, numeric ranges,
  local phrase proposals and reusable presets. Artist chips include collaborators
  while preserving complete artist credits and punctuation-sensitive names.
- Rust library queries and facets use versioned saved-metadata snapshots and
  compact result indices. Tag-only Apply refreshes affected rows incrementally.
- The command bar switches to read-only duplicate groups: verified byte copies,
  complete decoded-audio matches or likely recordings using local fingerprints,
  with progress, cancellation and evidence for review. Verified groups appear
  during scanning under track names, retaining copy rows, selection and scroll
  position as results arrive. Scan files sits below the sidebar's ready message;
  the ordinary file table stays visible until scanning starts. Selecting a result
  selects every group copy and compares saved tags and copy details in the sidebar.
- Overlay scrollbars fade in during vertical or horizontal scrolling and fade
  away after idle, without reserving table space. Both remain draggable.
- Grouped command ribbon with delayed tooltips, file selection and ordering,
  Autonumber, value formatting, tag removal and artwork import/export controls.
- Compact command dialogs offer Cancel, Stage and immediate Write. Write keeps
  existing staged proposals intact and retains confirmed progress and Undo.
- Autonumber owns track/disc display formats; artwork import supports a tag-based
  filename or the first available image in each track's folder.

### Changed

- Search stays open with value-only muted chips and one suggested rule per field.
  Regex and case-sensitive controls are removed; recalled presets search literally
  and case-insensitively too.
- Duplicates mode clears the previous query and reveals its inspector on compact
  layouts. Suggestions use only verified scan results, while Scan files always
  examines all opened files. Selected groups grow as more copies are verified.
- Duplicate comparison shows shared saved tags, differing fields, full copy paths,
  formats, durations and artwork status, with bounded pages for large groups.
- Row bands fill the viewport while data columns retain their chosen widths.
  Auto-fit measures full contents, and manual resizing disables automatic fitting.
- The existing panel control opens a smooth, width-limited sidebar. The folder
  bar, filter and player adapt while table columns retain their geometry.
- Transformations appear only in Tags. Playlist commands remain part of Export,
  and lyric import is reserved for its future backend.
- Preview feedback uses the shared notification system; the clipping status
  strip is removed. Selection highlighting works with editable staged tags.

### Fixed

- Bulk value formatting publishes one complete staged update instead of
  repeatedly rebuilding previews for each track.
- Native artwork picks and drops prepare images in the background without
  passing source image bytes through the frontend. Chosen images are explicitly
  marked as front covers while other embedded images remain intact.
- Rotated artwork encodes asynchronously while retaining the browser's image
  format and colour handling.
- Sidebar resizing preserves loaded table rows and active cell edits instead of
  rebuilding the table on each animation frame.
- Cancelled scans and stale search replies cannot restore dismissed results or
  suggestions. Keyboard group selection preserves pending previews and Apply scope.
- Large cell ranges avoid copying the full selection during scrolling. Variable
  row heights update an indexed layout while large libraries remain virtualized.
- Fractional row heights keep the scrollbar extent stable as tracks enter view.
- Artwork import avoids discarded track snapshots and repeated folder work.
  Immediate Write indexes affected paths when preserving larger staged plans.
- Unchanged Autonumber display formats avoid redundant table redraws.

## [1.4.4] - 2026-11-15

**Tagnetic Alpha 3** — safer backend operations, recovery and exports.

### Fixed

- Undo refuses uncertain interrupted copies and later text, artwork or whole-block
  changes. Whole-block batches retain before/after SHA-256 fingerprints, including
  private metadata the tag model cannot represent; older history remains readable.
- Apply checks captured block bytes and ID3 revisions before writing. Interrupted
  moves retain directory-pruning intent for recovery.
- Apply and BPM cancellation belong to the admitted operation. Image requests wait
  before using blocking workers; text-list reads are bounded and reject special files.
- Beatport sign-out invalidates pending authentication work, token refreshes share
  results, and release lookup retrieves complete bounded tracklists.
- Provider SOCKS support is explicit; release links and redirects are validated,
  and Soundeo tracks match exact release identities.
- Exports reject supported audio filenames. Split-playlist names stay portable,
  avoid case collisions, and are preflighted together before publishing.
- Settings use synced replacement files and preserve malformed originals. Failed
  reads prevent accidental replacement with defaults; recovery notices are visible.
- Preview playback survives unavailable startup audio and retries on Play. The
  player explains missing output, and unreadable rows show structured read details.
- Window navigation is restricted to each window's intended trust boundary.

### Verification notes

- Combined backend/frontend checks and the release platform matrix apply to this
  release. Whole-file fingerprints deliberately refuse later unrelated byte edits
  for block-changing batches; evidence-free legacy history keeps its prior rules.
- MCP collaboration remains a design exercise and is not included in this release.

## [1.4.3] - 2026-11-15

**Tagnetic Alpha 2** — clearer editing, intentional presets and smoother feedback.

### Added

- Hover/focus clear controls remove individual tags from selected files, including
  mixed values, while keeping Apply, Discard and field locks authoritative.
- Files-tab selected/total counts update immediately and count down as files finish
  applying. Fast renames retain visible top-to-bottom completion feedback.
- Search clearing removes results and rejects late responses without discarding
  staged edits. Import options include vinyl-side conversion and page size.

### Changed

- Transformation presets use a searchable sidebar, built-in icons, explicit Save
  and Save & close actions, and Enter-only rename confirmation.
- Online results load further pages on scrolling, retain existing cards and offer
  retry after errors instead of a permanent More button.
- Inspector headers, tabs, extra-field disclosures, artwork corners and scrolling
  fades follow the shared visual system; locks sit inside complete field surfaces.
- Remove redundant status text and give mixed-value placeholders quieter contrast.

### Fixed

- Returning compilation flags or typed values to their original state removes
  their pending changes; Discard restores the original mixed selection.
- Preserve preset drafts on failed saves, handle renamed active presets correctly,
  and keep focused search/rename outlines inside their surfaces.
- Keep inspector fades when opening help away from the bottom edge, and preserve
  search/paging state through cancellation, source changes and stale replies.

## [1.4.2] - 2026-11-14

**Tagnetic Alpha 1** — the first complete Tagnetic alpha for Windows, macOS and Linux.

### Added

- A compact import-field checklist beside search, with Artwork first and choices
  remembered between imports.
- Clear artwork indicators for embedded, missing and pending artwork.
- A complete eight-package release with SHA-256 checksums and source/build details.

### Changed

- Apply source tags in predictable sequential order, pairing selected files with
  checked source tracks from top to bottom and skipping unchecked source tracks.
- Sort tracks naturally within each folder while keeping folders in place.
- Simplify online release cards with clearer typography, grouped metadata and
  integrated Import controls; remove automatic matching and duration comparisons.
- Keep artwork actions available by right-clicking collapsed release covers.
- Show only actual changed rows and columns in Staged, retaining column order and
  readable tag headings, including abbreviations such as ID, CD and URL.
- Show tagging and renaming progress in the existing table cells from top to
  bottom, with scrolling, fast highlight fades and deselection on completion.
- Introduce Tagnetic branding throughout the interface, icons, packages and
  project links while retaining existing settings and Undo history.
- Redesign transformation presets with inline rule editing, grouped controls,
  field-specific Before/After examples and clear matching options.
- Manage presets through rename/copy/delete menus, with Undo for deletion and
  built-in presets kept read-only.
- Translate preset-editor messages into German, Spanish, French, Italian,
  Russian and Ukrainian.

### Fixed

- Remove staged changes when edited values are restored to their original values.
- Update artwork indicators after embedding or removal.
- Keep popups above other controls and animate source dropdowns.
- Keep rapid folder reversals smooth even after slow rendering.
- Respect a later focus move when a new preset rule requests delayed autofocus.
- Ignore macOS AppleDouble companion files when scanning removable drives.
- Point release guards, build publication and project links at the renamed
  `djhappyman/TAGnetic` repository; reject version reuse and other repositories.

## [1.4.1] - 2026-11-13

- Use a numeric personal app version so Linux RPM packages can be generated.
  Personal tags and app identity remain independent of upstream.

- Download provider images outside the source queue/lock with a six-download cap, preserving queue-based preparation and source spacing.
- Integrate progressive filter conditions while retaining preview validity and pending-filter Apply guards.
- Establish the personal fork README, preliminary roadmap and contribution ledger.
- Validate commits on Linux, Windows and macOS; package successful main commits as artifacts and publish matching personal tags only after all packages succeed.

## [1.4.0-personal.1] - 2026-11-13

Personal-fork release with the measured performance checkpoint, interaction fixes, and upstream provider improvements. Uses a separate application identity and version line; original-project update checks and installation are disabled.

### Fixed

- Accept provider artwork up to a bounded 64 MiB, including large Cover Art Archive originals (upstream #746).

- Retry a provider request once after a short rate-limit refusal, preserving longer pause handling (upstream #747).

- Show confirmed MusicBrainz cover thumbnails on collapsed release cards and avoid known-missing cover requests (upstream #748).

## [1.3.4] - 2026-11-10

A security update. The undo journal moves to SQLite 3.54.1, which fixes a flaw
that could hand back stale bytes from memory when a database is opened together
with a crafted write-ahead log. TagRex only ever opens its own journal, so the
exposure was low; nothing else changes.

### Security

- The undo journal now runs on SQLite 3.54.1, which fixes a flaw that could hand back stale bytes from memory when a database is opened together with a crafted write-ahead log (RUSTSEC-2026-0459). Only the app's own journal is ever opened, so exposure was low. This updates `rusqlite` to 0.41.1 and `libsqlite3-sys` to 0.39.1 ([#728](https://github.com/tagrex/tagrex/issues/728)).

## [1.3.3] - 2026-11-08

A small robustness release with two fixes from the first weekly fuzz run. A tag
write could damage an ID3v2 frame that was stored compressed, in some cases
leaving the whole file unreadable, and a damaged M4A could make the player ask
for tens of gigabytes of memory, which on Windows and Linux could crash the app.
Both are fixed; healthy files behave exactly as before.

### Fixed

- A write no longer damages an ID3v2 frame that was stored compressed. The tag library unpacks such a frame on read and writes it back plain, but the frame kept its "compressed" flag, so it went out claiming data it did not hold; with some frames the whole file could not be read afterwards ([#726](https://github.com/tagrex/tagrex/issues/726)).
- A damaged M4A can no longer make the player reserve tens of gigabytes. A sample table stating more entries than the file holds made the decoder ask for all of that memory up front, which on Windows and Linux could crash the app; such a file is now refused as damaged ([#727](https://github.com/tagrex/tagrex/issues/727)).

## [1.3.2] - 2026-11-07

A robustness release. TagRex now fuzzes its own file handling every week, and
the first runs found six ways a damaged or misnamed file could hurt: a tag write
could cut away the audio at the start of the file, change a file it reported it
had not written, or leave an Ogg file saved under another extension unreadable;
reading one AAC file could hang the app; and playing a broken file could stop
the player or crash the app. All six are fixed. Healthy files behave exactly as
before.

### Added

- Coverage-guided fuzzing of the tag read and write paths, the cover resize and the player's decode path, run weekly with the corpus kept between runs ([#719](https://github.com/tagrex/tagrex/issues/719)).

### Changed

- The README's install notes now say that an in-app update asks for your password on Linux, and for administrator rights on Windows when TagRex is installed in a protected folder ([#718](https://github.com/tagrex/tagrex/issues/718)).

### Fixed

- A damaged audio file no longer stops the player: one whose header the decoder failed on (an AIFF stating a sample rate of 0, an MP3 read as having no channels) stopped playback until a restart, and is now just a file that cannot be played ([#721](https://github.com/tagrex/tagrex/issues/721)).
- A write no longer cuts away the start of a damaged file. When the first bytes of an MP3 or AAC were broken and an ID3v2 tag sat further in, the tag library replaced everything up to that tag's end with the new one, audio included; a WAV whose header was damaged could lose nearly all of it. Such a file is now refused with an error and left as it was ([#720](https://github.com/tagrex/tagrex/issues/720)).
- A WAV or AIFF write that reports it could not write the tags now leaves the file exactly as it was; before, the attempt and the container repair behind it had already rewritten the file ([#722](https://github.com/tagrex/tagrex/issues/722)).
- An Ogg file (Vorbis, Opus, Speex) saved under another extension now gets the same write protection as one named `.ogg`/`.opus`/`.spx`: a write that would leave it unreadable or cut its audio is undone ([#723](https://github.com/tagrex/tagrex/issues/723)).
- Reading a damaged AAC file no longer hangs. The tag library could search the same spot of such a file for ever, and since folder listings read under one lock, the whole app waited with it; a read now ends after a bounded amount of reading ([#724](https://github.com/tagrex/tagrex/issues/724)).
- A damaged AAC file no longer crashes the app while it plays. The decoder could fail part-way through such a file on the audio output thread, which took the whole app down; the track now ends where it broke and the next one plays ([#725](https://github.com/tagrex/tagrex/issues/725)).

## [1.3.1] - 2026-11-07

A security update. HTTPS connections, which carry every online source's traffic
including a saved Discogs token, trusted certificates issued through emSign
intermediates whose private keys are publicly known, and no longer do. The one
behaviour change to check: if your proxy address holds a password with a literal
sequence such as `%40`, write its `%` as `%25`.

### Added

- A weekly and on-change check of the dependencies against published security advisories, plus monthly grouped dependency update proposals ([#712](https://github.com/tagrex/tagrex/issues/712)).
- Dependency update proposals no longer offer bumps that cannot compile: the `windows` crates move together, and `rten` waits for the crate that pins it ([#716](https://github.com/tagrex/tagrex/issues/716)).

### Changed

- Updated `ureq`, `tauri` and other locked dependencies. A percent-encoded proxy password now reaches the proxy decoded, so `p%40ss` sends `p@ss`; a password that literally contains a sequence such as `%40` has to write its `%` as `%25` ([#717](https://github.com/tagrex/tagrex/issues/717)).

### Security

- HTTPS connections no longer accept certificates issued through the distrusted emSign intermediates, whose private keys are publicly known. This updates `rustls-webpki` to 0.103.16 and `webpki-roots` to 1.0.11 (RUSTSEC-2026-0382, RUSTSEC-2026-0381, [#711](https://github.com/tagrex/tagrex/issues/711)).

## [1.3.0] - 2026-11-06

A release for older files whose text comes out as nonsense. Many of them keep
Cyrillic, Greek or East Asian text in a local code page under a Latin-1 label, so
`Кино` shows as `Êèíî`. Choose the code page in Settings and that text reads
correctly, without changing a byte of anything you don't edit. "Fix encoding" then
rewrites the selection in Unicode through the usual preview, and undo puts the old
bytes back.

### Added

- A setting, "Read Latin-1 text as", for older files that keep text in a local code page under a Latin-1 label, so that `Кино` no longer shows as `Êèíî`. It offers Windows-1251, KOI8-R, KOI8-U and nine other common code pages, and applies to ID3v1 tags and to ID3v2 frames marked Latin-1. Text nobody edits keeps its bytes, and edited text is written in Unicode. ID3v1 cannot hold Unicode, so it gets edited text in the same code page ([#698](https://github.com/tagrex/tagrex/issues/698)).
- "Fix encoding" beside the tag block line, with a code page chosen: it rewrites the Latin-1 text of the selection in Unicode through the usual preview, and undo puts the old bytes back. A file with only an ID3v1 tag gets an ID3v2 tag to hold its text ([#698](https://github.com/tagrex/tagrex/issues/698)).

## [1.2.1] - 2026-11-05

A release about very long releases and about files other tools wrote. A tracklist
with thousands of tracks now scrolls smoothly, and a click on a file no longer
freezes the app while one is open. A rename that only changes letter case works on
macOS and Windows, a year or comment stored under another common name reads as that
field, and a file whose date is free text can be edited again.

It also closes a rare trap in WavPack, APE and Musepack files: a tag that came out at
exactly 131 bytes made the file read as nonsense and refuse every write. A write can
no longer leave that, and a file already in that state reads correctly again.

### Changed

- CI builds and tests on macOS as well, on every push
  ([#704](https://github.com/tagrex/tagrex/issues/704)).

### Fixed

- A track or disc total with no number to go with it is flagged in the preview
  on MP3, WAV, AIFF and APE tags, which state the two as one value. Before, it
  was written as `0/12` and the file read back as track 0. Clearing a number now
  clears its total too, as a change the preview shows
  ([#700](https://github.com/tagrex/tagrex/issues/700)).
- A click on a file no longer freezes the app while a very long release is open:
  the length comparison with the selected files took a second or more at 3,353
  tracks, and now takes under a millisecond with the same result
  ([#701](https://github.com/tagrex/tagrex/issues/701)).
- A release tracklist with thousands of tracks scrolls smoothly: only the rows in
  and near view are drawn, while the ticks, the tally, Select all, the match and
  the import still cover every track
  ([#702](https://github.com/tagrex/tagrex/issues/702)).
- A `Retry-After` stated as a date is read as the seconds left until it, on every
  provider. Before, it was dropped and the provider's default wait of 60 s or 1 s
  was used ([#703](https://github.com/tagrex/tagrex/issues/703)).
- The preview says when a cover goes in at full size because it was too large to
  shrink. A JPEG of 16000x16000 px, or an interlaced PNG past the decoder's limit,
  ignored the size limit without a word
  ([#706](https://github.com/tagrex/tagrex/issues/706)).
- A rename that only changes letter case goes through on macOS and Windows, for a
  file and for its sidecars, and undoes. Before, it was refused as a collision with
  the file itself ([#707](https://github.com/tagrex/tagrex/issues/707)).
- A year stated as `date` and a comment stated as `comment` under a name of their
  own, as some encoders write them, read as the Year and Comment fields and are
  stored under the format's own name from the next write on. A `DESCRIPTION`
  reads as the comment only of a file with no comment; beside one it stays a field
  of its own, and clearing that comment shows in the preview what it becomes
  ([#705](https://github.com/tagrex/tagrex/issues/705)).
- A tag write can no longer leave a WavPack, APE or Musepack file reading as garbage.
  A tag that came out at exactly 131 bytes was taken for an ID3v1 tag, and the file
  then showed nonsense and refused further writes
  ([#708](https://github.com/tagrex/tagrex/issues/708)).
- A file whose date is free text, such as `May 1999`, can be edited again. Any change
  to it failed on Apply with "invalid year", about a field nobody touched. The date
  stays as it was, and a new value of that shape is still refused
  ([#709](https://github.com/tagrex/tagrex/issues/709)).
- A WavPack, APE or Musepack file whose tag was taken for an ID3v1 tag reads as what it
  really holds and takes writes again. Before, it showed nonsense and every write was
  refused ([#710](https://github.com/tagrex/tagrex/issues/710)).

## [1.2.0] - 2026-11-05

A release about not losing what is in your files. A change is in the undo
history before its first file is written, so a crash part-way can still be undone,
and undo refuses to run over later edits instead of overwriting them. Damaged
files no longer take the app down or lose audio on a save, and a value a format
cannot hold is flagged in the preview instead of being dropped after it.

Also new: cover art in APE tags and vinyl positions as track numbers. The saved
Discogs token and Beatport session are better protected, so updating is
recommended. On Windows an update now asks for administrator rights when TagRex
is installed under `Program Files`; a copy of 1.1.0 or 1.1.1 in that folder needs
this one installed by hand, run as administrator, to get it.

### Added

- Cover art in APE tags: WavPack, Monkey's Audio and Musepack files now show
  their embedded covers, and covers can be added, replaced and removed on them
  like on any other file
  ([#608](https://github.com/tagrex/tagrex/issues/608)).
- A vinyl position such as `A1`, `B` or `12a` can be entered as the track or
  disc number, in the editor and through a FROM NAME or FROM TEXT mask. MP4
  files store these numbers as integers, so there a position is still marked
  as a value the field cannot hold
  ([#641](https://github.com/tagrex/tagrex/issues/641)).
- **Settings › Online import › Track number** chooses how an import writes a
  vinyl position: **Number** (the default) writes `A1` as track 1, the
  numeric track number the tag standards define, and **Vinyl position**
  writes `A1` as it is. An MP4 file always gets the number
  ([#642](https://github.com/tagrex/tagrex/issues/642)).

### Changed

- Canary tests pin the two behaviours of the tag backend that the ID3v2.3
  fixes work around, so a dependency upgrade that changes either fails the
  build with the workaround to revisit, rather than writing frames twice
  ([#671](https://github.com/tagrex/tagrex/issues/671)).
- Regression tests pin the order of a multi-value Vorbis field (two artists,
  three genres) through repeated saves that edit another field, with a custom
  or an encoder comment in the block
  ([#681](https://github.com/tagrex/tagrex/issues/681)).
- Three audit harnesses (tag round-trip, executor failure injection and
  rollback, mutation fuzz) are kept as ignored tests that print every finding,
  for the next audit or dependency upgrade
  ([#682](https://github.com/tagrex/tagrex/issues/682)).
- Property tests pin the mask grammar in both directions: random patterns,
  tags and file names never panic, a separator in a value never reaches the
  rendered name, and what a mask renders it extracts back
  ([#689](https://github.com/tagrex/tagrex/issues/689)).
- A test previews, applies and undoes a rename with titles Windows and FAT
  refuse on real files, so the Windows CI job checks NTFS accepts the names
  ([#693](https://github.com/tagrex/tagrex/issues/693)).
- Saves, undo and the duplicate scan read each file fewer times: the ID3v2
  revision, whether an MP3 has an APE tag and the file's container are
  answered from a few bytes instead of a full parse, cover art included,
  which matters most for large covers on slow drives
  ([#690](https://github.com/tagrex/tagrex/issues/690)).

### Security

- The personal Discogs token goes only to Discogs, over HTTPS. A cover
  download sent it to whatever host the image address named, and in the
  clear over plain HTTP
  ([#674](https://github.com/tagrex/tagrex/issues/674)).
- The saved Discogs token and Beatport session are readable by their owner
  alone. They were readable by every account on the machine; a file an
  earlier version saved is tightened the next time the app reads it
  ([#675](https://github.com/tagrex/tagrex/issues/675)).

### Fixed

- A rename no longer overwrites a file when two targets differ only in letter
  case or Unicode form, which a case-insensitive file system treats as one
  name: the batch is refused and rolled back instead
  ([#605](https://github.com/tagrex/tagrex/issues/605)).
- Undo no longer replaces a file that was put at a moved file's old path, and
  no longer deletes a file that replaced a copy or a copy edited since; it
  stops and names the file instead. An undo that stopped half-way can now be
  run again and finishes the rest
  ([#604](https://github.com/tagrex/tagrex/issues/604)).
- Switching an ID3v2 tag between 2.3 and 2.4 no longer deletes its pictures,
  and undoing the switch keeps them too
  ([#607](https://github.com/tagrex/tagrex/issues/607)).
- Embedding, replacing or removing a cover on a FLAC, Ogg, Opus or WavPack file
  no longer deletes the file's custom fields
  ([#606](https://github.com/tagrex/tagrex/issues/606)).
- A custom field with several values (an M4A atom holding more than one, or a
  comment repeated in a FLAC or Ogg file) now shows all of them, and editing
  something else no longer cuts it down to one. An M4A custom field filed under
  another tagger's namespace stays there when the file is saved
  ([#609](https://github.com/tagrex/tagrex/issues/609)).
- The BPM of an M4A file written by another tagger is now shown, setting a BPM
  writes one integer tempo instead of adding a second, text one next to the
  old value, and clearing the tags removes the tempo too
  ([#610](https://github.com/tagrex/tagrex/issues/610)).
- An M4A tempo of 0, which many taggers write to mean there is none, no longer
  shows as a BPM of 0, and saving the file leaves it as it was
  ([#611](https://github.com/tagrex/tagrex/issues/611)).
- The URL field is now saved to FLAC, Ogg, Opus, M4A, WavPack, Monkey's Audio
  and Musepack files, as a `WWW` item; before, it was dropped on save without
  a word. A `WWW` item another tagger wrote now shows as the URL
  ([#613](https://github.com/tagrex/tagrex/issues/613)).
- A file whose APE tag the tag library misreads as an ID3v1 tag is no longer
  written to: the write used to replace the APE tag and lose everything in it,
  and is now refused with an error instead
  ([#614](https://github.com/tagrex/tagrex/issues/614)).
- The title, artist and album of an ID3v1 tag no longer disappear when the file
  also has an ID3v2 tag with no fields in it, such as one added just to hold a
  cover. They used to read as empty, and the next edit erased them from the
  ID3v1 tag too
  ([#615](https://github.com/tagrex/tagrex/issues/615)).
- Saving an M4A with a BPM no longer swaps the first values of a multi-value
  field such as the artist
  ([#618](https://github.com/tagrex/tagrex/issues/618)).
- Converting a tag block into another, or undoing a block's removal, now keeps
  its custom fields (ReplayGain values among them), its URL and an M4A's
  tempo, where the new block can hold them; where it cannot, the preview lists
  them as lost. Before, they were dropped while the preview called them kept.
  A conversion into APE also keeps every value of a multi-value field now
  ([#616](https://github.com/tagrex/tagrex/issues/616)).
- The preview of a conversion to ID3v1 now lists a field that ID3v1 cannot hold
  as written: text past 30 characters, or letters outside Latin-1, such as
  Cyrillic
  ([#617](https://github.com/tagrex/tagrex/issues/617)).
- Editing or clearing the rating of an MP3 or another ID3v2 file now reaches
  the file. Before, the save put the file's old rating frame back over the edit.
  A rating nobody touched is kept exactly as the file stored it, and other
  raters' frames are kept too
  ([#619](https://github.com/tagrex/tagrex/issues/619)).
- Saving tags to a WAV or an AIFF changes the file itself again instead of
  putting a new copy in its place: the file keeps its permissions, hard links
  and extended attributes, a read-only file is refused as it is for every other
  format, and the audio is no longer rewritten
  ([#620](https://github.com/tagrex/tagrex/issues/620)).
- Editing a WAV or an AIFF now also updates its RIFF INFO list or AIFF text
  chunks, which kept showing the old title, artist or comment to software that
  reads them. Only what such a block already states is updated or cleared:
  nothing is added, a block is never created, and the encoder, copyright and
  anything else the app has no field for are kept
  ([#621](https://github.com/tagrex/tagrex/issues/621)).
- Shrinking a cover before it is embedded no longer decodes a cover that
  already fits, and reads a very large PNG row by row: an 11500 px PNG took
  over 600 MB of memory to resize and now takes about a fifth of that. A PNG
  too large to decode at all was embedded at full size, and is resized now
  ([#622](https://github.com/tagrex/tagrex/issues/622)).
- Saving the same tags again writes the same bytes: the ID3v2 frames used to
  come out in a different order on every save. Frames a file already has keep
  their place, and new ones follow in a fixed order
  ([#623](https://github.com/tagrex/tagrex/issues/623)).
- Russian and Ukrainian: 19 messages put a count such as "3 files" after a
  preposition in the wrong grammatical case. They are reworded so the count
  stands where its form is correct
  ([#624](https://github.com/tagrex/tagrex/issues/624)).
- The built-in presets showed their English names and notes in every
  language: in the preset list, each job's presets menu, the preset editor and
  a copy made with Duplicate. They are translated in all seven languages now
  ([#625](https://github.com/tagrex/tagrex/issues/625)).
- Settings: the Media glyphs row (its label, its hint and the two descriptive
  choices in its menu) was English in every language
  ([#626](https://github.com/tagrex/tagrex/issues/626)).
- Shortcuts named the Space key, and off macOS the arrow keys, in English in
  every language ([#627](https://github.com/tagrex/tagrex/issues/627)).
- Editor: a screen reader heard the track and disc number inputs as the
  field's name followed by the English "number" and "total" in every language
  ([#628](https://github.com/tagrex/tagrex/issues/628)).
- Italian: four labels (the editor's Core group, a column's Pattern, the Mood
  field and the player's Stop) were still English
  ([#629](https://github.com/tagrex/tagrex/issues/629)).
- Six interface strings that nothing displays any more were still carried in
  all seven translations; they are removed
  ([#630](https://github.com/tagrex/tagrex/issues/630)).
- Spanish, French, Italian and German: about fifty messages put a plural
  participle or verb next to a count, so they read wrong for a single file
  or track ("1 pista numeradas"). They are reworded to read right at any
  count ([#631](https://github.com/tagrex/tagrex/issues/631)).
- Spanish: four messages called presets *ajustes*, the word for Settings,
  and five said *carátula* where the rest of the interface says *portada*
  ([#632](https://github.com/tagrex/tagrex/issues/632)).
- French: the case options read *bas* / *HAUT* instead of *minuscules* /
  *MAJUSCULES*, two messages stacked a double negative, a release was
  called both *sortie* and *parution*, and 35 strings let a colon,
  question mark or closing quote wrap onto a line of its own
  ([#633](https://github.com/tagrex/tagrex/issues/633)).
- Russian: wording fixes from a translation review, among them the case
  styles named as nouns, a vinyl position count in the wrong case, slang
  in the generator's labels, a reference to a button by a name it does not
  have, and locks and undo batches each called two different things
  ([#634](https://github.com/tagrex/tagrex/issues/634)).
- Ukrainian: wording fixes from a translation review, among them
  Russianisms, words used in a meaning they do not have (a keyboard layout
  for reorganising, "throw" for drop), slang, and a folder and a file name
  each called two different things. Russian and Ukrainian also counted
  merged field changes in the wrong case
  ([#635](https://github.com/tagrex/tagrex/issues/635)).
- German: the interface addressed the user both as *du* and as *Sie*, and
  called a track *Titel* or *Track*, a preset *Preset* or *Voreinstellung*
  and a release *Release* or *Veröffentlichung*. It now says *du*, *Track*,
  *Preset* and *Release* throughout, and a vinyl disc is no longer a CD
  ([#636](https://github.com/tagrex/tagrex/issues/636)).
- Italian: English jargon (staging, batch, rate limit, lookup, default and
  more) is replaced with ordinary Italian, a release is always *release*
  rather than sometimes *uscita*, two messages and a list heading agree
  with their subject, and field names use Italian capitalisation
  ([#637](https://github.com/tagrex/tagrex/issues/637)).
- The release country is one field under each format's standard name for
  it: `TXXX:MusicBrainz Album Release Country` on ID3v2, the matching
  freeform atom on MP4, `RELEASECOUNTRY` on Vorbis and APE and `ICNT` in a
  RIFF INFO block. An ID3v2 file used to show the standard frame as a field
  of its own, and an import or mask wrote the country as a `TXXX` or MP4
  atom named `RELEASECOUNTRY` that other software does not read. Those older
  items, and a `COUNTRY` one, now fold into the field and are rewritten under
  the standard name on the next save
  ([#612](https://github.com/tagrex/tagrex/issues/612)).
- A track or disc number keeps its leading zero. Any save turned `01/03`
  into `1/3` in ID3v2 and APE tags, and a FLAC or Ogg file stating `01`
  showed `1`. MP4 stores the numbers as integers, so it has no zero to keep
  ([#638](https://github.com/tagrex/tagrex/issues/638)).
- Converting a tag block or changing its ID3v2 revision keeps the leading
  zero of track and disc numbers too
  ([#639](https://github.com/tagrex/tagrex/issues/639)).
- A vinyl track position such as `B1/04` in an MP3 is no longer deleted by a
  save. It showed as the track total and any save, even of an unrelated
  field, dropped the frame; it now reads as track `B1` of `04` and goes back
  as the file had it. An APE tag kept the position on read but wrote `0/04`
  and lost a disc side such as `A`; it keeps both now
  ([#640](https://github.com/tagrex/tagrex/issues/640)).
- The tagger guide no longer says an import never brings the release's cover:
  it describes the **Cover art** import setting and the **Embed cover** button
  ([#643](https://github.com/tagrex/tagrex/issues/643)).
- An MP3 that iTunes has played no longer loses its gapless playback and Sound
  Check data on a save. iTunes keeps them in comment frames of their own
  (`iTunSMPB`, `iTunNORM`), which were read as the comment, so a file without a
  plain comment showed a row of hex numbers there, and every save dropped them.
  The comment is now the frame without a description, the others stay as they
  are, and an edited comment keeps the language and description its frame had
  instead of turning into `XXX`
  ([#644](https://github.com/tagrex/tagrex/issues/644)).
- A save no longer rewrites ReplayGain values in an MP3 under capitalised
  names: a `replaygain_track_gain` frame stays `replaygain_track_gain`, as do
  other user-text frames whose name differs from the standard spelling only in
  case ([#645](https://github.com/tagrex/tagrex/issues/645)).
- A save no longer renames the label of a FLAC or Ogg file. It was read from
  `ORGANIZATION` (the format's own name for it) or `LABEL` but always written
  back as `PUBLISHER`; it now goes back under the name the file used
  ([#646](https://github.com/tagrex/tagrex/issues/646)).
- The same holds now for every FLAC and Ogg field with more than one common
  name: `ALBUM ARTIST`, `TOTALTRACKS`, `TOTALDISCS` and the like stay as the
  file spells them instead of turning into `ALBUMARTIST`, `TRACKTOTAL` and
  `DISCTOTAL` on a save
  ([#647](https://github.com/tagrex/tagrex/issues/647)).
- Saving an MP3 whose ID3v2 tag has an extended header no longer cuts the
  first bytes of its audio, and an ID3v2.3 tag with one (in an MP3, an AIFF or
  a WAV) no longer reads as empty and then loses every frame on the next save.
  The extended header, which only holds a checksum, tag restrictions or a
  padding size, is dropped on save
  ([#648](https://github.com/tagrex/tagrex/issues/648)).
- Editing one field no longer cuts another field the file holds several values
  of, such as two `ARTISTS` or two label entries, down to its last value. A
  field nobody edited keeps every value it had, in every format
  ([#649](https://github.com/tagrex/tagrex/issues/649)).
- A save no longer renames FLAC and Ogg comments of fields nobody edited:
  `title` stays `title` instead of becoming `TITLE`, and a field the file
  states under two names (`ORGANIZATION` and `LABEL`, `TRACKTOTAL` and
  `totaltracks`) keeps both instead of losing one
  ([#650](https://github.com/tagrex/tagrex/issues/650)).
- That change no longer reorders another field's values on the same save: two
  artists stay in the order the file had them
  ([#651](https://github.com/tagrex/tagrex/issues/651)).
- A save no longer deletes what a WAV's INFO list or an AIFF's text chunks
  state beside an ID3v2 chunk that lacks it, such as a genre or an
  annotation only the legacy block had. Only a field you clear is taken out
  of it ([#652](https://github.com/tagrex/tagrex/issues/652)).
- The same for an MP3's ID3v1 tag: a year, album, track number or genre only
  the ID3v1 tag states is no longer deleted on a save; only a field you clear
  is taken out ([#653](https://github.com/tagrex/tagrex/issues/653)).
- Typing a value the rating field cannot hold, such as a bare `5`, no longer
  deletes the file's rating: the save is refused with a message showing the
  expected `email|stars|plays` form, and the file is left as it was
  ([#654](https://github.com/tagrex/tagrex/issues/654)).
- An MP3's APE tag now follows a save: an edited field is updated in it, a
  cleared one is taken out, and clearing every field removes the block, so
  a file whose only tag was APE no longer reads back unchanged after a clear
  or keeps stating the old values after an edit
  ([#655](https://github.com/tagrex/tagrex/issues/655)).
- Clearing every field no longer leaves behind a field only an ID3v1 tag, an
  APE tag, a WAV's INFO list or an AIFF's text chunks stated, which the file
  then read back as if it had not been cleared
  ([#656](https://github.com/tagrex/tagrex/issues/656)).
- A cleared comment no longer comes back on an MP3 that kept a second copy of
  it under a description of its own (such as `ID3v1 Comment`); the machine
  comment frames that hold gapless and loudness data stay
  ([#657](https://github.com/tagrex/tagrex/issues/657)).
- Undoing an older change no longer silently overwrites edits made to the
  same fields since, by a later change or by another program: the undo is
  refused, naming the file, and nothing is written. Undo the later change
  first. Changes recorded by an earlier version are undone as before
  ([#658](https://github.com/tagrex/tagrex/issues/658)).
- A change is now in the undo history before its first file is written, so
  if the app is killed or the machine loses power part-way through, the next
  start lists it in History as interrupted and it can be undone, instead of
  leaving changed files with nothing to undo
  ([#659](https://github.com/tagrex/tagrex/issues/659)).
- A genre an ID3v2.3 tag states as a number with its own name, such as
  `(17)Rock`, now reads once (`Rock`) instead of twice (`Rock; Rock`)
  ([#660](https://github.com/tagrex/tagrex/issues/660)).
- The CSV export writes a tag value that starts like a formula (`=`, `+`,
  `-`, `@`) as text, with a leading `'`, so a spreadsheet opening the file
  no longer runs it ([#661](https://github.com/tagrex/tagrex/issues/661)).
- The XML export leaves out control characters XML cannot hold, so a tag
  with one no longer makes the whole export unreadable to an XML parser
  ([#662](https://github.com/tagrex/tagrex/issues/662)).
- WavPack, Monkey's Audio and Musepack files now keep a BPM and a musical
  key: both are written to and read from the APE tag as `BPM` and
  `INITIALKEY`, where before they were dropped on save without a word
  ([#663](https://github.com/tagrex/tagrex/issues/663)).
- An ID3v1 tag padded with spaces no longer reads with its padding (a title
  followed by a run of spaces in the table, in file names and in the ID3v2
  tag a save creates), and a save that changes nothing in it leaves its
  bytes as they were ([#664](https://github.com/tagrex/tagrex/issues/664)).
- Saving an M4A file no longer reorders its atoms each time: the ones the
  file had keep its order, so saving the same tags again writes the same
  file ([#665](https://github.com/tagrex/tagrex/issues/665)).
- Writing a tag in ID3v2.3 keeps the album, artist and title sort orders,
  the release time and the other frames the backend calls 2.4-only, where
  before every 2.3 save, by preference or by conversion, dropped them
  ([#667](https://github.com/tagrex/tagrex/issues/667)).
- Undoing an edit, or a batch that fails part-way, puts each file back in
  the ID3v2 revision it was in: a 2.3 file no longer comes out of the undo
  as 2.4 ([#666](https://github.com/tagrex/tagrex/issues/666)).
- An ID3v2.3 year stated as a full date, `2021-09-08`, shows as the year
  and is kept on save. It used to be lost while the file was read, so it
  never showed and the next save removed it
  ([#668](https://github.com/tagrex/tagrex/issues/668)).
- Undoing the removal or conversion of a FLAC/OGG Vorbis comment block puts
  it back as it was: the encoder comment, the vendor string and the order
  and spelling of the names come back with the values, where before undo
  rebuilt the block from the fields the app knows
  ([#669](https://github.com/tagrex/tagrex/issues/669)).
- A save that leaves the genre as it was keeps the file's ID3v1 genre when
  the genre has no place in ID3v1's list, where before every save wrote
  "no genre" over it; an edit to such a genre still clears it
  ([#670](https://github.com/tagrex/tagrex/issues/670)).
- A provider server that stops answering no longer blocks every search,
  release and cover request until the app is restarted: each request gives
  up after 15 s to connect, 30 s for the answer to start and 120 s in all
  ([#673](https://github.com/tagrex/tagrex/issues/673)).
- A damaged undo journal no longer makes every library refuse to open: the
  journal is moved aside next to itself, a fresh one is started, and the app
  says once that earlier changes can no longer be undone and where the old
  file went ([#676](https://github.com/tagrex/tagrex/issues/676)).
- A custom field under a name the file's tag cannot hold (a non-ASCII name or
  one with `=` in Vorbis Comments, a reserved or one-letter name in APE) is
  flagged in the preview and refused before anything is written, where before
  it was saved without an error and gone on the next read
  ([#677](https://github.com/tagrex/tagrex/issues/677)).
- A rename or a transform no longer builds names Windows and the FAT32 or
  exFAT of a USB stick refuse or mangle: with the new **Safe file names**
  setting (on by default, always on under Windows) `:` becomes ` -`, `?` and
  `*` are left out, `" < > |` become `_`, a trailing dot or space is dropped
  and a reserved device name such as `CON` gets a `_`. Whatever the setting, a
  separator or `..` from a filename transform no longer moves the file, and a
  name is cut to 255 bytes keeping its extension
  ([#679](https://github.com/tagrex/tagrex/issues/679)).
- An undo refused because a file was edited since, by another program for
  instance, is no longer stuck for good: the refusal asks instead. **Undo the
  untouched**, the default, undoes every field that still reads as the batch
  left it and names each one it kept; **Undo all, overwrite later edits** puts
  every old value back; **Don't undo** writes nothing
  ([#680](https://github.com/tagrex/tagrex/issues/680)).
- The undo choice dialog stacks its three answers full width, so no label
  wraps in any language: the default on top, the one that overwrites outlined
  in red, "Don't undo" last. The file sits on its own line and the
  explanation is one sentence. The report of the fields it kept stays until
  closed, no longer in the error red
  ([#683](https://github.com/tagrex/tagrex/issues/683)).
- An edit of one field no longer rewrites every other ID3v2 text frame in
  another encoding: an unedited frame keeps the file's own, so a cp1251 title
  in a Latin-1 frame keeps its bytes for the players that read it that way,
  and a UTF-16 date keeps its encoding and its place in the tag
  ([#684](https://github.com/tagrex/tagrex/issues/684)).
- An MP3 whose ID3v2 text cannot be decoded as labelled (UTF-16 with no
  byte-order mark or of an odd length, cp1251 or cp1252 bytes marked as
  UTF-8) opens again, with that text read the way it was meant instead of the
  whole file refused; the next save writes it in a valid encoding
  ([#686](https://github.com/tagrex/tagrex/issues/686)).
- A damaged file on which the tag library itself fails (an Opus header with no
  channels, a Speex stream too short to time) is listed as unreadable instead
  of breaking every later command until a restart
  ([#687](https://github.com/tagrex/tagrex/issues/687)).
- A save to an Ogg file (Vorbis, Opus, Speex) whose stream holds junk between
  two pages is refused and the file left as it was, where the write used to
  report success with part of the audio gone
  ([#688](https://github.com/tagrex/tagrex/issues/688)).
- Every online source reads how long a rate limit lasts the same way. Soundeo
  ignored the time the server asked for and said to wait one second, and
  Beatport lost it when fetching a cover
  ([#692](https://github.com/tagrex/tagrex/issues/692)).
- The background fetch of track counts on the result cards pauses for as long
  as a rate limit asks and then tries that release again, where it went on
  sending into the limit and left that card with a dash. A server that keeps
  refusing ends the fetch after a few rounds
  ([#691](https://github.com/tagrex/tagrex/issues/691)).
- An update on Windows no longer stops at "Error opening file for writing" when
  TagRex is installed under `Program Files`: it asks for administrator rights
  and installs to the same folder. Copies of 1.1.0 and 1.1.1 in such a folder
  need one manual install to get this
  ([#699](https://github.com/tagrex/tagrex/issues/699)).
- A custom field named after a standard field in that format (`COMM` or `TIT2`
  in an MP3, `TITLE` in a FLAC, `trkn` in an M4A, or a spelling read as a
  standard field, such as `LABEL`) is flagged in the preview and refused before
  anything is written. Before, the save reported success and the value replaced
  that field, was added to it or was lost
  ([#694](https://github.com/tagrex/tagrex/issues/694)).
- A NUL character in a value, from a paste or a provider, is removed before the
  save. In an MP3, WAV, AIFF or APE tag it cut off the text before it or split
  the value in two. A custom field name with a NUL in it is flagged in the
  preview ([#695](https://github.com/tagrex/tagrex/issues/695)).
- A date an MP3, WAV or AIFF tag cannot hold is flagged in the preview: a month
  or day that does not exist (`1996-13-45`, `1996-02-30`) or a part that is not
  zero-padded (`1996-5`). Before, the first failed the whole save with a backend
  error and the second lost its month. FLAC and MP4 keep such a value as text
  ([#696](https://github.com/tagrex/tagrex/issues/696)).
- A number an M4A cannot hold is flagged in the preview: a track, disc or total
  of `0` or above 65535, and a BPM with a fraction or above 32767. Before, the
  save reported success and the track number was gone, `128.5` read back as `129`,
  and a very large BPM was stored in a form other players cannot read
  ([#697](https://github.com/tagrex/tagrex/issues/697)).

## [1.1.1] - 2026-11-02

A security fix, and the first release that installed copies of 1.1.0 receive
through the in-app updater. A cover image whose MIME type held markup could
reach the interface unescaped; the type is now sanitized on its way in, and the
main window runs under a Content-Security-Policy. Updating is recommended.

### Security

- The MIME type of a cover image, which comes from the audio file or from the
  image server, is now sanitized before the interface shows the cover, and the
  main window runs under a Content-Security-Policy that only lets the app's own
  scripts run ([#603](https://github.com/tagrex/tagrex/issues/603)).

## [1.1.0] - 2026-11-02

TagRex now updates itself. When a newer release is out, the note in the top bar
offers to install it: the app downloads the signed bundle for its platform,
checks the signature and restarts into the new version. This is the first
release that can do so, so it has to be installed by hand once; every release
after it arrives through the app. Also new: the Delete key moves the selected
files to the Trash, and a saved mask can be updated in place.

### Added

- **Delete moves the selected files to the Trash.** The same confirmation as
  the file menu's Move to Trash, with the focus on Cancel; Del on Windows and
  Linux, fn+⌫ or the Delete key on a Mac (⌘⌫ stays Discard). It does nothing
  in a text field or while a change is staged, can be rebound in Settings ›
  Shortcuts, and shows beside Move to Trash in the menu. (#600)
- **TagRex updates itself.** When a newer release is out, the note in the top
  bar reads Update to TagRex X: it asks first, downloads the update with its
  progress in the note, checks the signature against the key built into the
  app, installs it and restarts. macOS replaces the app in place, Windows runs
  the installer, Linux installs the new `.deb` or `.rpm` after the system's
  password prompt. Not while changes are staged or a BPM run is writing; the
  document button beside the note opens the release page. (#602)
- **Every release carries signed update bundles and a `latest.json`.** The
  macOS app as `.app.tar.gz`, the Windows installers and the Linux packages
  are signed with the project's update key, and one manifest names each
  platform's bundle and signature, which is what the app reads to update
  itself. (#601)

### Fixed

- **A saved mask can be updated in place.** Put a saved mask in a field from
  the list and edit it: opening the list again has its name filled in and the
  button reads Update, which replaces it. There was no way to change one
  except by typing its exact name again. (#599)
- **Release notes read as paragraphs on the release page.** The changelog
  wraps its lines, and the release page broke the text at every one of those
  wraps; the notes are now joined back into whole paragraphs and list items.
  (#598)

## [1.0.0] - 2026-10-28

TagRex 1.0. Everything the README describes is in place and meant for daily
use: editing tags in a table, renaming and sorting by masks with a function
language, reading tags back out of file names and text lists, transforms kept
as presets, lookups on Discogs, MusicBrainz and other sources, BPM detection,
cover art, tag block conversion, duplicate detection, exports and a
transactional undo journal, on macOS, Windows and Linux, in seven languages.
The changes in this release finish the work of 0.27: title case can keep small
words lowercase, unavailable controls are dimmed instead of striped, and an
audit of the whole interface evened out its heights, edges, labels and type.

### Added

- **Title case can keep small words lowercase.** A title-case rule has a tick
  that keeps articles, short prepositions and conjunctions lowercase unless
  they start or end the title or a part of it, so `lord of the rings - the
  return of the king` becomes `Lord of the Rings - The Return of the King`.
  The list is picked by language (English, German, Spanish, French, Italian)
  and editable as text. Off by default, so existing presets behave as before.
  (#537)

### Changed

- **Unavailable controls are dimmed instead of striped.** A disabled button,
  field, select or segment keeps its shape, border and colour at reduced
  strength, as on every platform, so a disabled main button is still the green
  one, only paler. Read-only values, such as a built-in preset's rules, keep
  full strength. Loading placeholders get a passing sheen instead of the
  stripes, which are left to areas that hold nothing: no cover, art not
  fetched, an unreadable row. (#597)
- **The README opens short.** Install, Tech stack and License are collapsed
  blocks now, and What it does stays expanded. (#584)
- **Every README section is a collapsed block, without the anchor icon.**
  Motivation, Non-goals, Build from source and Attribution join the other
  four, and the block titles are bold text instead of headings, so GitHub no
  longer draws its link icon over the expand triangle. (#585)
- **The README's open block has air under its title.** What it does no longer
  starts its first line right against the title, so the sections stop running
  into each other. (#586)
- **The README keeps real headings for its main sections.** Install, What it
  does, Motivation and License are headings again, so they show up in GitHub's
  outline and can be linked to; only Non-goals, Build from source, Tech stack
  and Attribution stay collapsed. (#587)

### Fixed

- **RENAMER's Preview rename behaves like every other run button.** With no
  folder open it was the one drawn disabled; it now stays live and, pressed
  with nothing selected, says to select a track, as the others do. (#595)
- **Icons are at the set sizes.** The player's buttons, the Settings group
  icons, the release card's import arrow and EDITOR's padlock were a pixel or
  two off the 15px and 12px sizes used everywhere else, and the grouping
  control's spacing is back on the scale. (#594)
- **Type and case read the same across the panels.** A panel head's count
  says "n selected" in every panel and reads as a note on the title, not in
  its capitals; ONLINE's Source is a field label like the others; Lab is no
  longer the one all-capitals entry in Settings; a job's options are set at the
  field labels' size; and FROM TEXT's buttons start their line. (#593)
- **Menus are consistent with each other.** The columns menu's three actions
  start on one edge instead of alternating sides, the filter presets save
  with the same field and button as the mask presets, and "Select all" is in
  sentence case like the rest of the edit menu. (#592)
- **Labels stay on one line in every language.** Settings' labels wrapped in
  every language, English included, and EXPORTER's in Russian, Ukrainian,
  French and Spanish: both now size their label column to the longest label.
  EDITOR's fits Russian "Album artist", and the TAGGER tabs scroll instead of
  wrapping in a narrow column. (#591)
- **The table, the TAGGER tabs and the empty states line up with the rest.**
  The table's first column, its folder bands and the duplicates view started
  at 10px and the TAGGER tabs at 20, against the 14px edge everything else
  shares; empty states sat 8px inside their neighbours. ONLINE's Vinyl side
  checkbox is centred on its label, and the folder band's dot sits evenly
  between the name and the count. (#590)
- **Buttons and fields share one height.** Text buttons were 31px and bare
  fields 29 to 32px beside 28px selects and input groups; all are 28 now. The
  table no longer grows taller by four pixels a row when a change is staged.
  (#589)
- **Clearing the preset editor's Try it on line goes back to the selected
  track.** An emptied line showed nothing; it now shows the track's value as a
  placeholder and tries the preset on it, until you type a sample of your
  own. (#583)

## [0.27.0] - 2026-10-27

This release is about writing masks and about how the app looks. RENAMER, FROM
NAME and FROM TEXT get a mask builder: the mask in a window of its own, the
placeholder reference open beside it and every selected file below with what
the mask makes of it, recomputed as you type. Each job now keeps its own ticked
transform presets, so a tidy-up meant for file names no longer runs on every
import. And the interface had a design pass across its windows, menus and side
panels: fields carry their buttons inside their border, long operations report
their outcome in one place, the library health menu folds away what found
nothing, in-app windows close on the side the platform closes, and every side
panel ends its jobs the same way.

### Added

- **A mask builder for RENAMER.** The button at the end of the mask row opens a
  window with the mask in a field of its own, the placeholder and function
  reference kept open beside it, and every selected file below as its current
  name and the one the mask gives it, recomputed as you type through the same
  call and rules as Preview. Rows are marked when the name stays, when a
  required placeholder is empty for that file, and when two files would get the
  same name; an error in the expression is a line under the field. Use this
  mask puts it in the box and stages the preview. (#540)
- **The mask builder opens nearly as large as the app window and can be
  resized** from its corner, keeping the size for next time. Each file is one
  line: a name too long for the list scrolls it sideways instead of wrapping
  across two. (#541)
- **A clear button in the mask builder** empties the mask to start over, with
  the caret left in the field; ⌘Z (Ctrl+Z) brings it back. (#542)
- **The transform presets are in reach from the mask builder.** A wand beside
  the field opens the Transform window over it, with the toolbar wand's dot
  and tooltip; ticking or editing a preset recomputes the list at once, and
  the summary says how many rules ran on the names. Escape closes the window on
  top first. (#543)
- **The mask field lines up with the list in the mask builder.** It spans the
  column edge to edge with the list under it, and its buttons sit at the right
  of the bar between the two, beside the summary. (#544)
- **The mask builder's field fits the mask and its buttons say what they do.**
  The field starts at one line and grows as the mask wraps, up to five, instead
  of an empty three-line box; the buttons under it are labelled Mask presets,
  Transform (with the number of rules that run) and Clear. (#545)
- **The mask builder is laid out in the house style.** The field's actions
  (clear, mask presets, Transform with its rule count) are the app's own icon
  buttons docked inside the field at the end of its first line, with the
  RENAMER mask row's icons; the two columns share their edges in one grid; a
  clash is the only shaded row, and a parse error outlines the field in red.
  (#546)
- **Fields carry their own buttons inside their border.** One input-group
  component across the app: the library path holds its recent-folders caret and
  folder button, the table filter its regex and case flags and a new clear
  button, the ONLINE query its caret, every mask (RENAMER, FROM NAME, FROM TEXT,
  the column pattern) its reference, presets and builder buttons, and the
  RENAMER destination a folder button in place of Choose… (clicking the path
  does the same). The panel's own actions, Search, Re-read and the filter
  presets, stay outside with their border. A pressed flag or an open menu shows
  in the accent colour. (#547)
- **The mask builder reads tags out of file names too.** Tags from the file
  name opens it from its mask field: every selected file's name, then a column
  for each tag the mask names, recomputed as you type through the same rules as
  Preview tags. A value the file already holds is muted, one a Transform rule
  changed is tinted with the raw reading in its tooltip, one the field cannot
  hold (A1 as a track number) is red and not written, and a name the mask does
  not fit says so across its row. The reference leaves out what cannot be read
  back. (#548)
- **The placeholder reference's filter has a clear button**, in the mask
  builder and in the ? popover alike: a × at the end of the box, shown while
  there is text in it. (#549)
- **The mask builder reads text lists too.** Tags from a text list opens it from
  its mask field: every line of the list, the file its track lands on (paired as
  Preview tags pairs them), and a column for each tag the mask names, with the
  same value states as for file names. A heading is "not a track · skipped", a
  track left without a file says so, and the summary counts tracks, skipped
  lines, tracks without a file and files without a track. (#550)
- **A built-in No underscore preset**: underscores to spaces, then the gaps
  collapsed and the ends trimmed, for every tag. Tick it for FROM NAME and
  `101_the_x_factor_-_desert_rain` reads as `the x factor` and `desert rain`.
  (#551)
- **Each job keeps its own ticked presets.** Importing a release, reading tags
  from names and text lists, renaming and GENERATOR each have their own set, so
  a tidy-up ticked for names read out of files (underscores, title case) no
  longer runs on every import. A preset with nothing for a job can't be ticked
  there. On first start every job's set is the old shared one, cut to the
  presets that apply to it, so nothing changes until you change it. (#555)
- **The preset editor and the Transform window are laid out in the house
  style.** A built-in preset reads as what it does instead of a striped form,
  with a Duplicate to change button beside its name. A rule's head holds an
  on/off checkbox, its kind and target, and the reorder and remove buttons; find
  and replace are two small input groups with the regex, match-case and
  whole-word flags inside the find field. The checklist shows each preset's
  target and rule count (or "not for this job"), bolds what runs, says how many
  presets and rules run above the list, and opens a preset with ›. A window over
  another one dims the app less. (#556)
- **The paragraphs of grammar under the masks are gone.** RENAMER, FROM NAME
  and FROM TEXT keep the field, its live result and one line about what the job
  itself does, with the ? and builder buttons drawn as they look. The grammar
  now leads the placeholder reference, as rows that insert a skeleton at the
  caret (an optional section arrives as `[]` with the caret inside), and it
  follows the direction: naming adds `%side%`, reading adds the fixed width that
  splits `101`, a text list adds `\t`. Opened for reading, the reference leaves
  out the functions, and its foot links to the mask guide. (#557)
- **Long operations read the same way, and so does their outcome.** BPM
  detection puts a Stop square in the status bar beside its count, and stopping
  freezes the count and greys the bar until the run ends; cancelling an Apply
  greys the diff bar the same way. The result is a report instead of a line of
  clauses: what was staged as its title, then a line for each other count, in
  red when it needs a look (no steady beat, could not be decoded). A report with
  a red line stays until its × is clicked; an error toast has a × too and stays
  six seconds. (#558)
- **The library health menu is laid out in the house style.** Its head says how
  many files need a look and stays put while the list scrolls. A check that
  finds nothing no longer takes a row: a group's empty checks share one muted
  line. Albums with gaps and values spelled several ways unfold by their own ›,
  so the details can be read without filtering, as the album or field and then
  the gap. The check that is on shows its file count on the button and sits in
  the filter box as a chip whose × clears it; the status line no longer repeats
  its name. (#559)
- **The small dialogs and context menus match the rest of the app.** Add column
  has the windows' title bar with a ×, muted labels, and an Align control that
  hugs its three buttons. A confirmation that destroys something (Move to
  Trash, deleting a preset, removing a tag block) has a red button and leaves
  the focus on Cancel, so Return no longer confirms a deletion. The right-click
  menus use the other menus' rows and hover instead of a green fill, show the
  shortcuts on the right, and mute Cut and Paste in a read-only field and
  Paste when the clipboard is empty. (#560)
- **The file menu runs Detect BPM and Clear tags**, on the same files as the
  rest of the menu, and every item in both right-click menus has an icon on the
  left and its shortcut on the right, as rebound in Settings. Detect BPM is left
  out when BPM detection is switched off. (#563)

### Fixed

- **RENAMER's live example stands out from the hints.** It sits in a framed
  box in the monospaced face, like FROM NAME's read-out of the same kind,
  instead of as one more line of coloured hint text. (#582)
- **A built-in preset says only that it is read-only.** The pill beside its
  name no longer repeats "Built-in", which the list's heading already says, and
  the "Duplicate to change" button beside it is gone: Duplicate under the list
  does the same. (#581)
- **The side panels keep their right margin** when the window starts in the
  background: a startup measurement that ran after a mode switch could find
  nothing to measure and set the margin to zero. (#580)
- **Number tracks lays out as two columns and a button.** Start at and Disc #
  sit one under the other at one width, the three checkboxes in a column beside
  them at the same height, and Number tracks on its own line under both. (#577)
- **Number tracks reads as one block of settings beside its button.** The
  Start at and Disc # fields and the checkboxes under them sit together, and
  Number tracks is centred beside them instead of on the checkboxes' line with
  an empty corner above it. (#576)
- **A run button beside a note is centred on it** (EXPORTER's read-only line,
  Vinyl sides) instead of lined up with its last line, where it looked dropped
  below the text. (#575)
- **EXPORTER's rows are evenly spaced again**: the hidden Report mask row no
  longer leaves a double gap between One per and File name. (#575)
- **RENAMER's two checkboxes are back together and in order.** Carry
  same-named files had moved onto the Preview rename line, below the move
  option and apart from it; it is back above it, and the button has its line
  to itself. (#574)
- **Number tracks' Start at and Disc # fields are sized to their numbers**
  instead of sharing the row half and half; Disc # shows "none" when blank and
  explains itself in its tooltip. (#573)
- **DEDUPLICATOR says "read-only" once**, beside Scan library, instead of
  again in the hint above; and RENAMER's "Carry the rest of the folder" and
  "Tidy up empty folders" start with a capital. (#572)
- **GENERATOR's Number tracks checkboxes start with a capital**, and with no
  presets of your own the Transform list says so as a muted note instead of in
  the small capitals of the headings around it. (#569)
- **EXPORTER's Report mask keeps its buttons in the field.** The placeholder
  and preset buttons had fallen onto a line of their own under the mask and
  were cut off; they now sit inside the field, as on every other mask. (#566)
- **The ? and builder marks in the panel hints sit on the line** instead of
  hanging below it and pushing the lines apart; RENAMER says "Select a file to
  see the name the mask gives it." where its example line was blank with
  nothing selected; and its "Carry same-named files" label starts with a
  capital like the one under it. (#567)
- **A run report no longer outlives the preview it describes.** Esc closes a
  report waiting to be read before it discards the preview, a report goes away
  when its preview is applied or discarded, and while a preview is staged the
  report sits right above the Apply and Discard bar, on its axis and at its
  width, instead of off-centre beside it. (#562)
- **A disabled select no longer repeats its caret across the box.** The rules
  of a built-in preset are read-only, and in the dark theme each rule's target
  showed a row of carets over its text; the caret is now drawn once, over the
  disabled stripes, in both themes. (#552)
- **The guide no longer says Library health has no cover check.** The Library
  health section of the file table guide lists No cover art under Missing and
  explains how it works, in place of a sentence left over from before the
  check existed. (#561)

### Changed

- **The side panels are laid out by two rules.** Jobs sit at the top at their
  own height, with the free height left below the last one, and GENERATOR's
  preset list is as tall as its rows, growing with the window only when it has
  more rows than fit. Each job ends in a grid of up to three equal cells with
  its run button in the last one, so a panel's run buttons line up on the
  right and a lone button spans the row; the cell is as wide as the longest run
  button in the interface language. Number tracks' fields and checkboxes fill
  that grid. This replaces the stretched list and the button rules of the last
  few changes. (#579)
- **Every side panel ends its job the same way.** The run button sits at the
  end of the block's last line, beside the options that only change the run
  (Number tracks' checkboxes, now a row that wraps; RENAMER's Carry same-named
  files) or beside the job's note (Vinyl sides, EXPORTER's read-only line,
  DEDUPLICATOR's lock), and moves under them only when the panel is too narrow.
  Number tracks and Vinyl sides say what they do in fewer words. (#571)
- **GENERATOR's preset list uses the panel's free height.** Number tracks and
  Vinyl sides sit at the bottom of the panel and the Transform list grows into
  the space above them; at the smallest window it keeps its old height and the
  panel scrolls. (#568)
- **The in-app windows close where the platform closes.** On macOS the × of
  Settings, the mask builder, Transform, the preset editor and Add column sits
  at the start of the window's head, on the same side as the traffic lights; on
  Windows it stays at the end; on Linux it follows the desktop's own button
  layout (GNOME or KDE), the end when that can't be read. Everywhere the × now
  lines up with the content edge below it. (#565)
- **The tag library moves to lofty 0.25.5.** The release fixes corruption when
  writing OGG files whose packets do not end on a page boundary, panics and
  deleted atoms on some MP4 writes, 64-bit MP4 atoms, AIFF comment chunks with
  padding, and write errors for a few ID3v2 keys. A WAV, AIFF, MP3, FLAC and
  M4A copy each survived six alternating long and short writes with the audio
  untouched. (#553)

## [0.26.0] - 2026-10-24

TagRex now measures BPM from the audio: select files and the metronome on the
table toolbar finds their tempo with a beat tracker built into the app, then
stages it for the usual preview, Apply and undo. A range setting matches
libraries that write fast tracks at half tempo, and DJ mixes are skipped.
Library health also learns to find albums with tracks missing, and the keyboard
gains ⇧⌘X to clear the selected files' tags and Esc to discard a staged plan or
stop a running detection.

### Added

- **⇧⌘X clears the selected files' tags.** Ctrl+Shift+X on Windows and Linux.
  It stages the same preview as the eraser on the table toolbar, so ⌘↩ applies
  it and undo takes it back; it can be rebound in Settings › Shortcuts. (#532)
- **Library health finds albums with tracks missing.** For each album and
  disc, the track numbers from 1 to the track total that no file has, or the
  gaps between the numbers present when there is no total; the menu lists the
  albums with what each is missing. A total that counts the whole release
  while each disc is numbered from 1 is recognised, and a lone track from an
  album, among unrelated files, doesn't count. (#534)
- **BPM detection from the audio.** The metronome on the table toolbar (⇧⌘B,
  Ctrl+Shift+B on Windows and Linux) measures the tempo of the selected files
  with a neural beat tracker that runs inside the app, with no download and no
  native library, and stages it in the BPM field for the usual preview, Apply
  and undo. The run goes in the background with a count in the status bar, and
  the button turns into a Stop that keeps what was measured so far. A new
  setting, Detected BPM range, halves or doubles the result into a range such
  as 70-140 for libraries that write fast tracks at half tempo; on a sample of
  real files tagged by a DJ application that made every measured tempo agree.
  (#536)
- **BPM detection skips long files and can be switched off.** A file longer
  than 20 minutes, a DJ mix in practice, has no single tempo and took as long
  as dozens of tracks, so it is passed over by the length its header states,
  without decoding, and counted in the toast. The limit can be changed or set
  to 0 for none, and a Detect BPM switch hides the toolbar button and quiets
  its shortcut; both sit with the range under a BPM detection subheading in
  Settings › Tags and covers. (#538)
- **Esc stops a running BPM detection**, as its Stop button does, keeping what
  was measured; the next Esc discards that preview. A menu that is open or a
  text field with the cursor keeps Esc for itself, as with the discard on Esc.
  (#539)
- **Esc discards a staged plan.** Like the Discard button and ⌘⌫, but only when
  nothing else Esc closes is open: one press closes a menu or popover and leaves
  the plan alone, and Esc in a text field stays the field's. (#533)

## [0.25.0] - 2026-10-21

The media keys now work on all three platforms: on Windows the preview player
joins the system media controls, so the keyboard's media keys, headphone buttons
and the media panel above Quick Settings drive it and show the playing track and
its cover, as macOS and Linux already did. On Linux the .deb and .rpm now file
TagRex under Audio and hand it the folder it is opened with. Everywhere, the
file table's toolbar now lines up under the path field.

### Added

- **On Windows the media keys drive the preview player.** TagRex joins the
  system media controls, so the keyboard's media keys, headphone buttons and
  the media panel above Quick Settings play, pause and skip it, and the panel
  shows the playing track's title, artist and cover — seeking too, on Windows
  versions whose panel has a position bar. This completes the set begun on
  macOS and Linux. (#515)

### Fixed

- **The table toolbar lines up under the path field.** Its first button sat
  2 px left of the library path above it; both rows now share one left edge.
  (#531)
- **On Linux, TagRex is filed under Audio and opens the folder it is given.**
  The .deb and .rpm installed a menu entry with no category, so desktops put it
  under Other, and "Open With → TagRex" on a folder started it without the
  folder. The entry now carries the Audio and Music categories and passes what
  it is opened with on to the app. (#530)

## [0.24.1] - 2026-10-19

A fix-up release from running the app on a real untagged CD rip. AIFF files
with padding before their audio now play and draw their waveform, files are
listed `1, 2, …, 10` instead of `1, 10, 11, …, 2`, and Auto-match lines up such
a folder by its file names — using the lengths for what the names leave open —
where it used to drop most of it. Seeking into the last seconds of a track no
longer stops playback, and Shift-click adds a range to the selection.

### Fixed

- **AIFF files with padding before their audio play and draw a waveform.**
  An AIFF may start its samples some way into the sound chunk, and the decoder
  refused every such file, so the player skipped it and the seek bar stayed
  empty; whole rips come out of some tools that way. The player now reads them
  as if the padding weren't there — the file itself is not changed. (#525)
- **Files are listed `1, 2, …, 10`, not `1, 10, 11, …, 2`.** With no column
  sort the table shows the folder's order, and that compared names as text; it
  now orders numbers as numbers and letters regardless of case, the way a file
  manager does. Opening or re-reading a folder also no longer skips a column
  sort the header shows. (#526)
- **Auto-match recognises untagged files by name against credited titles.** A
  file named `10 Throw` met a release track `Throw (Massimino L. Remix)` as two
  different titles, so a folder of such files matched nothing by name and fell
  back to lining up lengths in file order, which dropped every file out of that
  order. The track number in front of a name no longer counts, a mix credit on
  one side only no longer keeps the titles apart, spacing (`Oh No` / `Ohno`)
  and a listing's one-letter typo don't either, and the length decides between
  two mixes of one title. (#527)
- **Auto-match and Match by length use what the other one knows.** Auto-match
  places what the names left by length — a file named after its artist takes
  the one free track its length points to — and Match by length lets the names
  choose between tracks too alike in length to tell apart. On a two-disc
  compilation with three such pairs each now lines up all fourteen files of the
  first disc, where they placed thirteen and eight. (#529)
- **Seeking into the last seconds of a track goes on to the next one.** A click
  on the waveform's last slice could end the track before the player had asked
  for the next, and playback stopped; a seek that close to the end now queues
  the next track first. (#528)

### Changed

- **Shift-click adds a range instead of replacing the selection.** Select rows
  1–25, ⌘/Ctrl-click row 27 and Shift-click row 51, and both blocks are
  selected — the range is added to what the ⌘/Ctrl-click left, as in a file
  manager, where it used to wipe the first block and leave a row-by-row
  ⌘-click as the only way to skip one. A plain click followed by Shift-click
  works as before. (#523)
- **AcoustID is no longer listed as coming.** Measured on a real club-music
  collection it named about 30% of files, and only 3–10% of the untagged rips
  and vinyl it would be for; the README's "Not yet" promise is gone and the
  numbers are on the issue. (#60)
- **The file table guide lists ⌘/Ctrl-A and click-to-deselect.** It still said
  there was no ⌘/Ctrl-A, months after the shortcut arrived. (#524)

## [0.24.0] - 2026-10-18

This release reads tags out of a tracklist and lets the system drive the
player. FROM TEXT, a new TAGGER sub-tab, takes a tracklist pasted from a forum
post, a CD insert or a release page and hands each track to a selected file,
with a mask it can suggest from the list's own layout and the tabs and dashes
that trip masks up made visible. The Mac's media keys, the Now Playing widget
and headphone buttons now control the preview player, as MPRIS clients do on
Linux, and the Mac app is signed as TagRex rather than under a generated name.

### Added

- **The Mac's media keys drive the preview player.** Play/pause, next and
  previous on the keyboard, headphone controls and the Now Playing widget in
  Control Center work on it, and the widget shows the playing track's title,
  artist, album and cover and can move its position. TagRex registers as a
  media player instead of capturing the keys, so it needs no Accessibility
  permission and does not take the keys from another player while that one is
  playing. (#218)
- **Tags from a text list.** A new FROM TEXT sub-tab in TAGGER reads a pasted
  or opened tracklist with a mask, the way FROM NAME reads a file name, and
  hands the nth track to the nth selected file. Lines the mask doesn't fit — a
  heading, a side label — are skipped rather than paired, the panel says how
  tracks, files and skipped lines add up before anything is staged, and `\t`
  in the mask matches the tabs of a table copied from a web page. (#61)
- **FROM TEXT shows the characters a mask trips over.** Its read-out marks
  tabs as ⇥ and tints dashes and spaces that only look like `-` and a space —
  a page's en dash, a non-breaking space — naming each in a tooltip; the list
  itself is left as it is. When no line fits, it shows a track line rather than
  the heading, and says to write tabs as `\t` when the list has them. (#521)
- **FROM TEXT can suggest the mask.** **Suggest mask** reads one off the list's
  own layout — a table's columns, or a plain line's number, dash and length,
  with the dash the list itself uses — and keeps it only if it reads at least
  one line. It fills the mask box when pressed, never on its own. (#522)
- **On Linux the preview player is an MPRIS media player.** It appears on the
  session bus as TagRex, so the media keys, the desktop's media widget and
  `playerctl` can play, pause, stop, skip and seek it, and they show the
  playing track's title, artist, album, length and cover. Without a session bus
  the app runs as before and only says so once on the console. (#516)

### Changed

- **Dependencies refreshed: Tauri 2.12.4.** The Tauri runtime and its dialog,
  clipboard and single-instance plugins move to their latest patch releases,
  along with rustls, tokio, serde_json and the rest of the dependency tree. The
  Windows app now carries the C runtime inside its executable instead of
  relying on the system's copy. (#510)
- **The minimum Rust version is 1.90.** Tauri already required it, so the
  1.89 the project declared could not build the app; the whole workspace is now
  built and tested on 1.90 to back the number. (#512)
- **Discogs cleanup also drops the name-variation asterisk.** A release page
  marks an artist credited under a variation of their name with `*` — `NBG*`,
  `Wish Mountain* & Oxygen` — and a tracklist copied from it into FROM TEXT
  kept it. The preset now removes it from the artist and album artist, at the
  end of a name or before what joins it to the next; an asterisk that is part of
  a name (`*NSYNC`) stays, and titles are not touched. This changes the preset
  for everyone who has it ticked. (#520)
- **The preview player moves to rodio 0.23.** It brings a newer audio output
  layer (cpal 0.18) underneath playback; nothing changes in how the player
  behaves. (#511)

### Fixed

- **Bluetooth headphones work with the new audio layer.** With rodio 0.23 the
  player could not open headphones that take a smaller audio buffer than it
  asked for, and dropped back to idle the moment a track started; it now
  retries with a buffer the device accepts. Found before release — 0.23.0
  plays through them as it always did. (#513)
- **The Mac app is signed as TagRex.** Only its executable carried a
  signature, under a generated name, so macOS showed that name and a blank icon
  for it — in the Now Playing widget once playback stops, for one. The whole
  app is now signed under its bundle identifier. (#514)
- **The Linux and Windows builds pass their lint check.** The media session
  from #218 left its shared types unused on those platforms, which failed the
  build's warnings check there before it reached a release. (#517)

## [0.23.0] - 2026-10-17

This release is mostly about keeping your files safe. Writing tags no longer
damages WAV files, and a WAV already damaged that way is repaired by its next
edit. Saving no longer cuts the time off a date written the way ffmpeg writes
it. MP3s with padding before their audio, which refused every write, can be
tagged again. The macOS download is now one universal app that also runs on
Intel Macs. A cell you edit in the table is written when you press Enter, and
undo takes it back.

### Changed

- **A cell you edit in the table is written when you press Enter.** It used to
  wait for **Preview edits** in the status bar and then **Apply** — two clicks to
  confirm a value already on screen. Now Enter, or leaving the cell, writes it as
  a change of its own that the undo arrow and ⌘Z take back; Escape leaves the
  cell as it was; a value the field cannot hold is not written and the cell goes
  back to what the file says. The row stays put even when its column is the sort
  key. **Preview edits** is gone; edits across a selection in EDITOR, imports and
  GENERATOR still show their plan first. (#507)
- **The macOS release build runs on the macos-15 runner.** GitHub retires
  macos-14 on 2 November 2026 and fails jobs on it during scheduled brownouts
  until then, which would have published a release without its macOS download.
  The app still runs on macOS 10.13 and later. (#508)
- **Intel Macs are supported.** The macOS download is now one universal app,
  native on both Apple Silicon and Intel, built on the same runner as before;
  it is about twice the size it was. (#509)
- **base64 0.23.** The encoder that carries cover images and saved tag blocks
  between the app's two halves moves to its current major version; nothing
  about either changes. (#417)
- **lofty 0.25.4.** The tag library was held at 0.25.3 for a bug that
  shortens a file whose tags run to its very end when they get smaller; only a
  file with no audio after its tags can meet it, and real tracks always have
  some. The hold is lifted. (#416)
- **A file that holds tags but no audio is no longer written to.** A FLAC with
  no audio frame after its metadata, or an MP3 that is nothing but its tag
  block, is the one shape that tag library bug can damage; such a file now
  gets a clear error and is left exactly as it was. (#416)
- **thiserror 2.** The library behind the app's error types moves to its
  current major version; every error message reads exactly as before. (#418)
- **The README tagline is in plain language.** It says what TagRex does for
  you — edit in a table, see every change before it is written, undo a batch
  even after a restart, fill tags from the online sources — instead of
  describing its internals
  ([#493](https://github.com/tagrex/tagrex/issues/493)).
- **A short animation in the README.** Under the hero image, a looping demo
  selects sixteen files, previews a rename as a diff in the table, applies it
  and undoes it
  ([#494](https://github.com/tagrex/tagrex/issues/494)).
- **The README screenshots follow the GitHub theme.** The Tagger table and the
  rename diff come in a dark and a light version, scaled to twice their
  displayed width, and the page shows the one that matches the viewer's theme
  ([#495](https://github.com/tagrex/tagrex/issues/495)).
- **The README demo tells the whole story.** The animation now follows a real
  release from start to finish: open untagged files, search Discogs, match the
  release and write the tags, play a track, preview a rename into a new folder,
  apply it and undo it, with the typing and the tooltips left in
  ([#496](https://github.com/tagrex/tagrex/issues/496)).
- **The README demo follows the GitHub theme.** The walkthrough comes in a dark
  and a light version, each with a hairline border instead of a shadow, and the
  page shows the one that matches the viewer's theme
  ([#497](https://github.com/tagrex/tagrex/issues/497)).
- **The README images follow the theme chosen on GitHub.** They were switched
  by the operating system theme, so a light system with the dark GitHub theme
  still showed the light pictures; they now use GitHub's own light and dark
  image markers, which follow the site theme (and the system one when the site
  is set to follow it)
  ([#498](https://github.com/tagrex/tagrex/issues/498)).
- **A before-and-after of the files in the README.** Under the diff screenshot,
  two Finder windows show the same batch on disk: the numbered files before
  Apply, and the new folder with the renamed files after
  ([#499](https://github.com/tagrex/tagrex/issues/499)).
- **The Finder pair follows the GitHub theme.** The before-and-after windows
  come in a dark and a light version, picked like the other images
  ([#500](https://github.com/tagrex/tagrex/issues/500)).
- **The light Finder "before" shot matches the story.** The files show the
  plain audio icon, as in the dark pair, since they have no cover until the
  tags are written; both pairs are shown at the same scale
  ([#501](https://github.com/tagrex/tagrex/issues/501)).
- **The README Install section says what to expect.** It explains that the
  macOS and Windows builds are unsigned and warn on the first launch, how to get
  past the warning, and that Linux has only `.deb` and `.rpm` for now, with the
  install commands
  ([#502](https://github.com/tagrex/tagrex/issues/502)).

### Fixed

- **Saving tags no longer cuts the time off a date written the ffmpeg way.**
  A timestamp such as `2010-05-27 14:43:18` — a space where the standard
  wants a `T`, common in converted MP3s — was read as the date alone, so any
  edit to the file, and the undo of removing its ID3v2 block, wrote it back as
  `2010-05-27`; an edit also left the frame in the file twice. Untouched
  timestamps now keep their exact text and appear once; one you change or
  clear is written as you left it. (#504)
- **Writing tags no longer damages WAV files.** The tag library left a WAV's
  RIFF size short of the file after a write, and the next write — an undo,
  another edit — then added a fresh tag past what it took for junk, until the
  file ended in a chunk claiming gigabytes and its tags no longer read. A WAV
  that already arrived with a short size could not be edited at all. TagRex now
  writes a WAV's (and, for the undo and revision paths too, an AIFF's) ID3 chunk
  itself: the audio and every other chunk stay byte for byte, the size is
  recomputed, and a file damaged this way is put right by its next edit. (#505)
- **MP3s with padding before their audio can be tagged again.** A file whose
  audio starts more than 1 KB past its tag — an encoder's empty, padded tag
  followed by a run of zeros — opened fine but every write to it failed with
  "failed to write to file", because the format check before a write looked a
  shorter distance for the audio than the one at read time. Writes now look as
  far as reads do. (#506)

## [0.22.2] - 2026-10-12

A tidy-up of Settings. The groups are fewer and easier to reach: General comes
first and holds the language, theme and update check, the cover settings sit
with the tag defaults, and the top-bar button is a gear instead of sliders.
The Settings › LAB fonts start at Sans and a 12 px table.

### Changed

- **Cover art settings sit with the tag defaults.** The two rows (maximum size
  and JPEG quality) had a group of their own; they are now under a Cover art
  heading in a group called Tags and covers, with one Reset to defaults for the
  whole group ([#492](https://github.com/tagrex/tagrex/issues/492)).
- **Settings has a gear icon.** The top-bar button was a set of sliders, easy to
  mistake for an equaliser or a filter; it is now a gear drawn in the app's own
  outline style ([#490](https://github.com/tagrex/tagrex/issues/490)).
- **General is the first group in Settings.** The group that held the language,
  theme and accent, formerly Display, is renamed General and now also holds the
  update check, which sat under Network among the proxy settings. It comes
  first because it has the language, which has to be easy to reach when the
  interface is in a language you cannot read; the window opens on it until you
  choose another group, and the group you left is remembered by name rather
  than by position ([#489](https://github.com/tagrex/tagrex/issues/489),
  [#491](https://github.com/tagrex/tagrex/issues/491)).
- **New defaults in Settings › LAB.** The value font is Sans and the table
  font 12 px out of the box, instead of Mono and 11 px; a value you have chosen
  yourself is kept, and Reset to defaults returns to the new ones
  ([#488](https://github.com/tagrex/tagrex/issues/488)).

## [0.22.1] - 2026-10-12

A follow-up about Library health. It can now find files without a cover, and the
"same value spelled differently" check no longer guesses which spelling is the
right one: it flags every file holding any spelling and lists the values that
differ in the menu.

### Fixed

- **Library health shows what differs instead of picking a spelling.** The
  "same value spelled differently" check used to take the commonest spelling as
  the right one and flag the rest, which blamed an arbitrary copy when two were
  equally common (an album present twice, tagged "Various" in one and "various"
  in the other). It now flags every file holding any spelling of a split value
  and lists the values under the check in the menu, such as "Album artist:
  Various ×15 · various ×15", so the choice is yours
  ([#486](https://github.com/tagrex/tagrex/issues/486),
  [#487](https://github.com/tagrex/tagrex/issues/487)).

### Added

- **Library health finds files without a cover.** A "No cover art" check sits
  with the missing tags. It reads whether any tag block carries a picture from
  the same pass that already reads the tags, so it costs nothing extra on open;
  a folder image next to the files does not count
  ([#447](https://github.com/tagrex/tagrex/issues/447)).

## [0.22.0] - 2026-10-11

This release is about Settings, which had grown into one long side panel. It is
now a window with the groups listed on the left, each with an icon, one group
filling the pane at a time, and a search that shows every group with a match;
Discogs and Beatport share a Sources group. The note that a newer release
exists moved into the top bar beside the mode tabs, and pressing Check now shows
its result on Linux again.

### Changed

- **The new-version note moved to the top bar.** It sits beside the mode tabs,
  larger and set like them, instead of small in the status bar; the Settings
  text says so too. A lone checkbox in a Settings row now starts at the left of
  the value column on every system instead of landing at an engine-dependent
  spot ([#478](https://github.com/tagrex/tagrex/issues/478)).
- **"Check now" and its result sit tight under the update checkbox.** They
  were two loosely spaced lines apart from it; now they read as one group, the
  result on its own line below the button
  ([#479](https://github.com/tagrex/tagrex/issues/479)).
- **"Check now" sits on the update checkbox's own line.** What the check found
  appears on a line below it, and only once there is something to say
  ([#480](https://github.com/tagrex/tagrex/issues/480)).
- **Check now shows its result on Linux again.** The line saying what the
  check found stayed hidden in the Linux web view; the row is now shown from code
  instead of by a style rule ([#481](https://github.com/tagrex/tagrex/issues/481)).
- **Settings is a window with the groups listed on the left.** It had grown into
  one long side panel of ten groups; now the list sits on the left and one group
  fills the pane, so any group is a click away. The search stays above the list
  and shows every group with a match; the last group opened is remembered, and
  Up/Down move through the list ([#482](https://github.com/tagrex/tagrex/issues/482)).
- **Discogs and Beatport share one Sources group in Settings.** They had a group
  of one row each; now they sit under Sources, a heading per source
  ([#483](https://github.com/tagrex/tagrex/issues/483)).
- **The Settings search box matches the other fields.** It was the browser's
  bare search field, with its own border and focus outline; it now uses the
  shared field style and focus ring ([#484](https://github.com/tagrex/tagrex/issues/484)).
- **The groups in Settings have icons.** Each group in the list on the left gets
  one from the app's own outline set, so they are quicker to tell apart
  ([#485](https://github.com/tagrex/tagrex/issues/485)).

## [0.21.0] - 2026-10-11

This release is about trusting TagRex with a big library, on every desktop.
Applying a plan shows its progress and can be cancelled, a write that fails
part-way puts everything back, and undoing a big batch no longer freezes the
window or takes minutes. A Library health menu finds what needs fixing, the
interface follows the chosen language everywhere (and switches live), text is
larger and easier to read on Windows and Linux, and the app remembers its window
and tells you when a newer release exists.

### Added

- **Settings can be searched.** A box at the top narrows the page to the
  settings that match, by name and in the interface's language, across all
  groups ([#439](https://github.com/tagrex/tagrex/issues/439)).
- **Each Settings group can be reset to its defaults.** A Reset to defaults
  link appears at the top of a group, and only while something in it differs
  from how TagRex ships. The Discogs token and the Beatport account are never
  touched ([#438](https://github.com/tagrex/tagrex/issues/438)).
- **TagRex tells you when a newer release exists.** At start-up it asks
  GitHub's public Releases API for the latest published version and, if it is
  newer than the one running, shows a quiet note in the status bar that opens
  the releases page (the cross skips that version). Nothing is downloaded or
  installed. On by default; Settings › Network has a switch to turn it off,
  and a Check now button
  ([#435](https://github.com/tagrex/tagrex/issues/435)).
- **Library health.** A button next to the presets lists ready-made checks with
  a count each: missing tags, a title that is just the file name, a year that
  is not a year, stray spaces, track numbers above their total or repeated,
  albums whose tracks disagree, the same artist or genre spelled several ways,
  unreadable files and files with several tag blocks. Choosing one narrows the
  table to the files it flags, so what needs fixing is one click away
  ([#436](https://github.com/tagrex/tagrex/issues/436)).
- **Apply shows its progress and can be cancelled.** While a plan is being
  written, the bar at the bottom of the table swaps its buttons for a progress
  bar, the file in hand and a Cancel button. Cancelling stops before the next
  file and puts back everything written so far, so the library is left as it
  was and nothing is recorded in the undo history
  ([#437](https://github.com/tagrex/tagrex/issues/437)).

### Changed

- **The filter box fills the toolbar row.** The buttons after it sit at the
  right edge of the file table instead of wherever the box happens to end, so
  they stay put when the window is resized
  ([#473](https://github.com/tagrex/tagrex/issues/473)).
- **The window reopens where you left it.** Size, position and the maximized
  or full-screen state of the main window are remembered between launches
  ([#434](https://github.com/tagrex/tagrex/issues/434)).
- **Issue forms.** Reporting a bug or suggesting a feature on GitHub now opens
  a short form (version, system, file format, steps), and questions and ideas
  are pointed to Discussions
  ([#443](https://github.com/tagrex/tagrex/issues/443)).
- **A screenshot in the README.** The repository page now shows what the
  Tagger view looks like
  ([#444](https://github.com/tagrex/tagrex/issues/444)).
- **A change plan in the README.** A second screenshot shows a rename
  previewed as a diff inside the table, before anything is written
  ([#445](https://github.com/tagrex/tagrex/issues/445)).
- **A hero image in the README.** The top of the repository page now shows the
  Tagger, Renamer and Deduplicator windows overlapped, in both themes; the two
  single screenshots moved next to the paragraphs they illustrate and show the
  current interface
  ([#450](https://github.com/tagrex/tagrex/issues/450)).
- **The Tagger leads the hero image.** It is the front window now, so the
  release card, the track-length match and the preview player are the first
  things the page shows
  ([#451](https://github.com/tagrex/tagrex/issues/451)).
- **Both themes in the hero image.** The front Tagger window is split along a
  diagonal, light on one side and dark on the other
  ([#452](https://github.com/tagrex/tagrex/issues/452)).
- **The hero image follows the GitHub theme.** The diagonal split is gone: the
  same three windows are shown in a dark and a light version, and the page
  picks the one that matches the viewer's theme
  ([#453](https://github.com/tagrex/tagrex/issues/453)).
- **No grey box around the hero image.** Its shadows were cut off at the image
  edge and showed as a hard-edged rectangle on a light page; they are softer
  now and fade out inside the picture
  ([#454](https://github.com/tagrex/tagrex/issues/454)).
- **The hero image shadows fade out completely.** The picture has more room
  around the windows, so no edge keeps a trace of shadow, and the files were
  renamed so a cached copy of the earlier version is not shown
  ([#455](https://github.com/tagrex/tagrex/issues/455)).
- **Platforms and stack with logos in the README.** Two short lines under the
  tagline say what TagRex runs on and what it is built with, each item with
  its logo
  ([#456](https://github.com/tagrex/tagrex/issues/456)).
- **The platforms and stack block is aligned.** It is a picture now, in a dark
  and a light version like the hero image, so the labels, logos and names
  line up in a fixed grid
  ([#457](https://github.com/tagrex/tagrex/issues/457)).
- **Logos are centred on their labels.** In the same picture each logo now
  sits on the middle of the cap height of its name and the icons are sized by
  visual weight, so the thin Linux mark no longer looks smaller than the solid
  Windows and Rust ones
  ([#458](https://github.com/tagrex/tagrex/issues/458)).
- **A cascade layout for the hero image.** The three windows are larger and
  overlap as a staircase, so they fill the picture and their text is readable
  at the README width
  ([#459](https://github.com/tagrex/tagrex/issues/459)).
- **The tech stack lists its key libraries.** The README credits lofty, rodio
  and Symphonia, SQLite and the bundled IBM Plex fonts, with links
  ([#460](https://github.com/tagrex/tagrex/issues/460)).
- **Architecture diagrams.** `docs/architecture.md` now draws the plan pipeline
  (producers, the one gate, preview, apply, undo journal) and the crate layers
  ([#461](https://github.com/tagrex/tagrex/issues/461)).
- **JetBrains Mono is credited.** The README tech stack named only IBM Plex,
  but the bundled monospace font is JetBrains Mono
  ([#463](https://github.com/tagrex/tagrex/issues/463)).
- **The font licences ship with the fonts.** The SIL Open Font License text and
  the IBM and JetBrains copyright notices sit next to the bundled fonts in
  `app/ui/assets/THIRD-PARTY-FONT-LICENSES.md`, so they are in the repository
  and inside the app alike; a style comment that called JetBrains Mono
  Apache-2.0 now says what the font itself says
  ([#462](https://github.com/tagrex/tagrex/issues/462)).

### Fixed

- **The length difference in a release tracklist, the volume button's
  tooltip, a locked column's tooltip and a release group's header speak the
  chosen language.** They were the last of the strings found by the
  interface-wide pass ([#477](https://github.com/tagrex/tagrex/issues/477)).
- **More of the interface speaks the chosen language.** Toasts, the tooltips
  and hints of the table, the cover editor, the player's repeat and mute buttons,
  the transform rule editor (rule names, step buttons, case styles, the
  transliteration note), the duplicate finder's headings, the lock buttons, the
  Beatport sign-in text, the names of the well-known custom tags, the labels of a
  staged change and the word shown in a cleared cell were written in English in
  every language. They come from the catalogues now, in all seven languages
  ([#475](https://github.com/tagrex/tagrex/issues/475)).
- **Switching the language repaints the texts built at run time.** The release
  cards and their open tracklists, the folder bands and the status line in the
  table, and the Library health button follow the switch at once instead of
  after a search or a restart; a release card's "— tracks" placeholder is
  translated too ([#476](https://github.com/tagrex/tagrex/issues/476)).
- **The release tracklist, the status bar and the folder band speak the chosen
  language.** Auto-match, Embed cover, the artwork buttons and their tooltips,
  the "N / M selected" and "N of M lengths match" readouts, the label picker and
  the empty-state texts were English in every language; so were "N files · N
  selected" at the bottom and the file count on a folder's band
  ([#474](https://github.com/tagrex/tagrex/issues/474)).
- **The "N / M selected" readout of a release's tracklist stays in view.** It
  used to sit at the far right of the scrolling title column and only came into
  view after scrolling to the end of the longest title; it is pinned to the
  right edge of the card now, so it stays put while the titles scroll
  ([#471](https://github.com/tagrex/tagrex/issues/471),
  [#472](https://github.com/tagrex/tagrex/issues/472)).
- **The filter box shows its whole placeholder.** The box is a little wider; with
  the larger text the hint was cut off at the right
  ([#470](https://github.com/tagrex/tagrex/issues/470)).
- **Small text is larger and darker.** The type scale moves up a pixel
  (10, 11, 12 and 13 px become 11, 12, 13 and 14), and the grey of secondary
  text goes one step darker again. Thin strokes at the old sizes were
  anti-aliased to a light grey that no colour change alone could fix, so the
  text stayed hard to read on Windows and Linux after the previous darkening
  ([#467](https://github.com/tagrex/tagrex/issues/467)).
- **The waveform's bars are even on every display scale.** They are drawn on
  the device pixel grid now, so on scales such as 125% or 150% no bar comes out
  thinner or fainter than its neighbours
  ([#469](https://github.com/tagrex/tagrex/issues/469)).
- **The waveform no longer keeps a green frame after a click.** The frame is
  shown for keyboard focus only now
  ([#468](https://github.com/tagrex/tagrex/issues/468)).
- **Secondary text is easier to read on the light theme.** The grey of field
  labels, hints, counts and column headings is a step darker (contrast 6.5
  instead of 5.0 on the panel). It passed the accessibility threshold already,
  but at 10 and 11 pixels it was faint, most of all on Windows
  ([#466](https://github.com/tagrex/tagrex/issues/466)).
- **A tooltip keeps a gap before its keyboard shortcut.** The shortcut sat
  against the text ("Choose a folder to openCtrl+O") because a rule meant for a
  tooltip made only of the shortcut also matched every other
  ([#465](https://github.com/tagrex/tagrex/issues/465)).
- **Windows: the folder button opens the folder it was given.** The path the
  chooser handed back lost every backslash on its way to the library
  (`C:Usersme`), so choosing a folder showed "No such folder" while dragging it
  in worked. A path typed or pasted in the path bar was affected the same way
  ([#464](https://github.com/tagrex/tagrex/issues/464)).
- **Undo and the history no longer take minutes on a big undo journal.** The
  journal's tables had no indexes, so reading or deleting a batch scanned whole
  tables once per file: with a few batches of 20,000 files, undoing even a tiny
  batch took about three minutes and the history list the same. They are indexed
  now (an existing journal is fixed the next time it opens): the same undo takes
  milliseconds and the history under a second. Undo also reads only the batch it
  undoes, and the history is fetched off the main thread, so the window stays
  alive while it loads
  ([#449](https://github.com/tagrex/tagrex/issues/449)).
- **Undoing a big batch no longer freezes the window.** Undo ran on the main
  thread, so rolling back thousands of files (about 4.5 seconds for 20,000 on a
  local disk) left the window unable to repaint or take a click. It now runs in
  the background and shows a progress bar in the status bar
  ([#448](https://github.com/tagrex/tagrex/issues/448)).
- **Settings › Network keeps Proxy and Rate limit together.** The update-check
  rows moved below them, so the explanation of the update check no longer sits
  between the two request settings
  ([#446](https://github.com/tagrex/tagrex/issues/446)).
- **A failed Apply says so when it could not put everything back.** If the
  rollback after a failed write cannot restore a file, move or folder, the
  error now names how many items are not as they were and the first of them,
  instead of reporting only the original failure
  ([#442](https://github.com/tagrex/tagrex/issues/442)).
- **A write that fails part-way through Apply no longer leaves the library
  half-changed.** Files written before the failure, moves, copies and the
  folders created for them are now put back before the error is shown, so
  nothing is left that Undo could not reach ([#441](https://github.com/tagrex/tagrex/issues/441)).

## [0.20.0] - 2026-10-10

This release is about language and the keyboard. The interface now also speaks
German, Spanish and French. These are first drafts written by the maintainers
rather than native speakers, so if one of them is your language, a review in
#430 would help. The work also caught the places that had stayed English, or
stuck to the start-up language, in every translation, and the mode names
TAGGER, RENAMER and the rest now read the same in every language. The main
actions — apply, discard, undo, open, the filter, the player, the modes — have
keyboard shortcuts, each rebindable in Settings › Shortcuts, and the accent
colour can be picked in Settings › Display.

### Added

- **The interface speaks German.** A first draft by the maintainers rather
  than a native speaker, offered as Deutsch in Settings › Display and picked
  by Auto on a German system; corrections from native speakers are welcome.
  (#427)
- **The interface speaks Spanish.** A first draft by the maintainers rather
  than a native speaker, offered as Español in Settings › Display and picked
  by Auto on a Spanish system; corrections from native speakers are welcome.
  (#428)
- **The interface speaks French.** A first draft by the maintainers rather
  than a native speaker, offered as Français in Settings › Display and picked
  by Auto on a French system; corrections from native speakers are welcome.
  (#429)
- **Pick the accent colour** (Settings › Display, #431): nine swatches, the brand
  green first and still the default, or any colour from the custom swatch, with
  a Reset. It applies live, in light and dark, and survives a restart. Text on
  the accent stays readable, so a pale pick is darkened a little rather than
  refused; the green of confirmed states and the red of errors do not change.
- **Keyboard shortcuts for the main actions, rebindable in Settings.** Apply
  (⌘↩), Discard (⌘⌫), undo the last batch (⌘Z), open (⌘O) and re-read (⌘R) a
  folder, the filter (⌘F), play/pause (⌥Space; Ctrl+Shift+Space on Windows and
  Linux), previous/next track (⌘←/⌘→), the five modes (⌘1–⌘5), the side panel
  (⌥⌘S) and Settings (⌘,) — Ctrl instead of ⌘ outside macOS. Settings ›
  Shortcuts lists them all: click one and press a new combination; one already
  taken is refused with the action holding it named, and each resets on its
  own or all at once. They follow the physical key, so a Cyrillic layout no
  longer breaks ⌘A; a text field keeps its own keys, and tooltips show each
  button's shortcut. (#432)

### Changed

- **The side-panel toggle sits at the far right of the top bar**, past Undo
  and Settings and right above the panel it shows and hides. (#421)
- **The mode names read the same in every language.** TAGGER, RENAMER,
  GENERATOR, DEDUPLICATOR and EXPORTER are the app's own vocabulary — the guide
  and the interface's messages use them as they are — but the Russian and
  Ukrainian tabs had translated them. The tabs now keep the names everywhere;
  the tooltip saying what a mode does is still translated. (#424)

### Fixed

- **Dragging a row toward the edge of a scrolling list scrolls it.** In the
  column picker, once it was taller than its popover, a column could only be
  dragged to a row already on screen — moving one above them meant scrolling
  first and starting the drag again. Holding the pointer near the top or bottom
  edge now scrolls the list, faster the closer to the edge, and the drop marker
  follows the rows as they move. The same goes for every list that reorders by
  dragging. (#419)
- **Letting go of a dragged row outside the list cancels the move.** Where it
  landed used to be decided by the last place the pointer moved over, so a
  quick flick off the list, or leaving the window, still applied the drop
  marker shown a moment before. The release point now decides: outside the
  list nothing moves. (#420)
- **Settings › Online import names its fields in the interface's language.**
  The list of what an import may write came from the backend as fixed English
  labels and stayed "Title", "Artist"… in every language; each row now carries
  a catalogue key, and switching the language with Settings open relabels it on
  the spot. Reported by @giallorosso84. (#422)
- **The file table's column names follow a language switch at once.** The
  header row and the Group by menu kept the language the app started in until
  the next launch. (#423)
- **The Group by menu and the column picker are translated to the last
  word.** The menu's "None", the button's "Group by: …" tooltip and the
  "(always shown)" note on the column picker's File row were English in every
  language. The tooltip also names the current grouping from the moment the
  app starts, where it used to show a generic description until a grouping
  was picked. (#425)
- **The Add column dialog fits its labels in every language.** Its label
  column was a fixed width that English fit, so a longer label such as
  «Выравнивание» ran under the align buttons; it now takes the widest label's
  width, with the fields still starting on one line. Left / Center / Right fill
  their control evenly, and the dialog's title and confirm button — "Add
  column" or "Edit column", "Add column" or "Save" — are translated instead of
  English everywhere, as are the column picker's tooltip and accessible names
  for editing and removing one of your columns. (#426)
- **The player waveform repaints when the theme or the accent changes** (#433),
  instead of keeping the old colours on a paused track until the next update.

## [0.19.0] - 2026-10-10

This release reworks the two places where a batch of files gets reshaped.
RENAMER is now one mask instead of two separate patterns: a `/` in it sorts
files into subfolders, an example of what it produces updates as you type, a
mask that can't render says which tag is empty, and the preview groups files
under the folder they land in. Transform presets are now made in their own
Presets window, which shows the result on a sample as you edit; to run them you
tick them in one shared list, and each job takes only the rules aimed at what it
produces. The interface also speaks Italian, thanks to a contributed
translation, and lofty and Tauri are updated.

### Added

- **The interface speaks Italian.** A full translation contributed by
  @giallorosso84 — thank you! The strings added since it was made were
  translated to match, and Italian is in the language list and picked by Auto
  on an Italian system. (#413, #279)
- **The interface language is picked from a list.** A button per language
  stopped fitting the settings row as languages were added; each is still
  named in itself, and a choice still applies at once. (#412)
- **The preset editor shows what a preset does as you build it.** Under the
  rules, "Try it on" takes a sample — the selected file's title or name, or a
  made-up one — and shows the result for each target the preset has rules
  for (tags, file name), updating with every edit. It runs through the same
  code as a real rename or import, so a rule that can't build (a broken
  regex) says so there too. (#394)
- **RENAMER has its own switches for what travels with a track.** "Carry
  same-named files" (lyrics, cue sheets, per-track covers) sits above the
  reorganize toggle, and "carry the rest of the folder" among the reorganize
  options, next to "tidy up empty folders" — they used to be buried in
  Settings, away from the preview they change. Settings keeps the list of
  extensions. (#405)
- **Presets are ticked, not copied into a chain.** The dialog behind the wand
  is now a checklist of every preset: what is ticked runs as part of importing
  a release, reading tags from file names, renaming and GENERATOR's Preview
  changes. The set is shared, and each job takes only the rules aimed at what
  it produces — tag rules for imports and FROM NAME, file-name rules for
  RENAMER — so a renaming preset never touches the tags FROM NAME reads. Each
  job's existing chain carries over as one of your presets, ticked where it
  was doing something. (#392)
- **A Presets window: the one place presets are made and changed.** Opened
  with **Edit presets…** from the transform block, it lists your presets and
  the built-in ones and shows the open preset's rules in the familiar rule
  cards, with New, Duplicate, Delete and renaming in place. Built-ins open
  read-only — Duplicate makes a copy you can change — and your presets save
  as you go. (#391)
- **Clicking a group in the transform dialog adds its rules to the chain
  instead of replacing it.** Picking a second preset used to throw the first
  one away without a word, so a chain couldn't be built from several presets
  by clicking them; **Clear rules** remains the way to start over. (#388)
- **RENAMER is one operation instead of two disconnected halves, with a live
  example as you type.** It used to split "rename" and "reorganize into
  folders" into separate patterns, each with its own Preview button that
  only showed a full diff, never a quick glance — so nothing on screen said
  what a pattern would actually produce before clicking through. One mask
  field now covers both — `/` or `\` in it sorts into
  subfolders wherever the file already is, the same way a plain rename
  always has, backed by `preview_rename` itself now supporting folder
  separators (anchored at each file's own current folder, not a shared
  root) — and a live single-track example renders under the field as it's
  typed, the same idea FROM NAME's own probe already used. "Also move or
  copy into a different folder" is a checkbox on top, revealing the
  destination/Move-Copy/tidy-up-empty-folders controls only when it's
  checked, instead of a permanently-visible second pattern to keep in sync
  by hand. (#382)
- **A rename or move preview that sends files into another folder is grouped
  by where they land.** Each staged row used to carry its own `↳ folder/`
  line, so fifteen tracks going into one new folder showed the same path
  fifteen times, at double row height, without saying whether the folder
  already existed. The table now groups the preview under one header per
  destination — `→ subfolder/` for an in-place rename, `→ Destination/ ›
  subfolder/` when reorganizing elsewhere — tagged **new folder** when it
  doesn't exist yet, with single-line rows showing just the new names. Files
  the plan leaves alone follow in one "Staying where they are" group. (#385)
- **The mode tabs (TAGGER/RENAMER/GENERATOR/DEDUPLICATOR/EXPORTER) read a
  step bigger and as one connected group instead of each floating on its
  own.** Labels are a step bigger (12px to 13px). An earlier pass in this
  same cycle also gave every tab the width of the longest label
  (DEDUPLICATOR) with centered content, so the row would read as a uniform
  set of slots — in practice a short label sat in the middle of a lot of
  empty padding, and the tabs looked separate rather than grouped even at a
  tight gap. Reverted to each tab's own content width, with the gap between
  them closed to 0 and the horizontal padding tightened, so the row reads
  as one connected strip instead. All platforms — this is the tabs' own
  layout, not part of the macOS-only overlay title bar below. (#369, #377)
- **On macOS, the brand sits beside the traffic lights instead of below
  them.** The window's title bar is now transparent and overlaid on the
  app's own top bar (`titleBarStyle: "Overlay"`), so there's no separate
  native title strip taking up vertical space above the mode tabs — just
  the traffic-light buttons floating over the same row the brand and tabs
  already live in. macOS only; other platforms are unaffected. (#362)
- **Fixed: the overlay title bar's row was misaligned with the traffic
  lights, and the window couldn't be dragged.** The row's own min-height
  wasn't enough on its own — `.topbar`'s existing top padding was still
  stacking on top of it. And `data-tauri-drag-region` silently did nothing
  because `core:window:allow-start-dragging` isn't part of Tauri's
  `core:default` permission set; it needs requesting explicitly. (#363)
- **The traffic lights sit at row 1's exact vertical center with a
  symmetric top/left inset and a little breathing room from the window's
  top edge, the brand mark reads as an actual brand mark next to the
  mode tabs instead of smaller text beside them, and the lights-to-brand
  gap now matches the brand-to-tabs gap.** Rather than fight CSS to match
  wherever macOS puts the buttons by default, `trafficLightPosition` in
  `tauri.conf.json` places them precisely — calibrated against the row's
  real height (driven by the tab buttons' own padding, not a guessed CSS
  band) and the buttons' own measured width, rather than guessed values.
  The brand text went from 12px to 20px in stages (13px, then 15px, were
  both still too timid a nudge to actually register next to the tab
  labels' uppercase, letter-spaced weight). (#364, #365, #366, #367,
  #368)
- **The Discogs API attribution notice.** Discogs' API Terms of Use require the
  application to state that it uses Discogs' API and is not affiliated with them;
  it now appears in the README and the TAGGER guide (the terms allow it to live in
  the documentation). The provider itself was already using the API the sanctioned
  way — the user's own token, a descriptive User-Agent, rate limiting — this is
  just the missing notice. (#361)

### Changed

- **Dependencies refreshed: lofty 0.25.3, Tauri 2.12.** lofty's tag writers
  pick up fixes for several ways a write could damage a file — WAV files whose
  ID3v2 chunk carried padding, MP4 files with no tags yet, and stray ID3v2
  headers mid-stream. lofty is held below 0.25.4 for now: that release
  truncates a FLAC or MP3 whose tag runs to the end of the file when the tag
  shrinks, and the bound comes off once a fixed release is out. (#415)

### Fixed

- **The Add column dialog labels its pattern field "Pattern" again**, not the
  raw key `renamer.pattern` it showed after RENAMER's second pattern was
  removed. (#414)
- **RENAMER says which tag is missing when a mask can't name a file.** A
  placeholder outside `[ ]` is required, so `%disc%` on a digital release with
  no disc number left every file out — and the example just said "No
  change". It now names the empty placeholder and how to make it optional, in
  the example and after Preview. (#411)
- **A move or copy preview that changes nothing says so instead of failing.**
  It showed "TypeError: null is not an object (evaluating
  'previewPlan.changes')" rather than "Nothing to move". (#410)
- **ONLINE's query suggestions are as wide as the search box they drop
  from**, like the recent-folders list. (#408)
- **The recent-folders list is as wide as the path box it drops from**, not
  as wide as its longest entry. (#407)
- **RENAMER's reorganize options keep the panel's spacing.** Into, Files and
  the carry toggle under them stacked with no gap, while the toggles above
  sat 8px apart. (#406)
- **System files like `.DS_Store` are no longer carried along, and no longer
  keep an emptied folder from being tidied away.** Finder's hidden bookkeeping
  file travelled with an album as an extra file nobody could see, and left
  behind it would have blocked "tidy up empty folders"; it is now skipped
  and removed with the folder (also `._*`, `Thumbs.db`, `desktop.ini`). (#404)
- **A folder's leftovers are shown on the folder they go to, not as the first
  track's sidecars.** Loose art, a rip log or a Scans folder carried along
  with an album appeared as "+N sidecars" on whichever track came first. The
  destination header now says "+ N files from the folder" and names them, and
  a track's badge counts only its own same-named files. (#403)
- **RENAMER remembers its mask across restarts.** A relaunch put the default
  `%artist% - %title%` back instead of the pattern last used, although FROM
  NAME and RENAMER's own reorganize options were already remembered. (#402)
- **The top bar shows the same /tagrex/ wordmark as the repo page.** It was
  text in the interface font — a proportional sans — while the logo on
  GitHub is set in a bold monospace; the app now draws the wordmark's own
  outlines in the theme's accent colour, centred on the window buttons by
  the height of its slashes. (#401)
- **Bandcamp and Soundeo searches load as many results as Show says, not
  all of them.** Both sources answer with one ranked list — about 50 albums on
  Bandcamp — and all of it came back at once, with every hit's page fetched
  in the background to fill its card. They now return the page size asked for,
  and Load more fetches the next ones. (#400)
- **Round label art sits straight on the card instead of boxed in a square.**
  A cover printed as a round record label on white (a whole label's
  catalogue is often sleeved that way) looked forced into the framed square.
  The app now recognises it when the cover loads — white corners, a circle
  reaching the edges — and drops the frame around it. Ordinary covers keep
  the frame. (#397)
- **…and round label art is cut to its own circle, in both themes.** The
  first version blended the white corners into the card, which the app's web
  view ignored inside the card, so the white square stayed. The cover is now
  clipped to the circle it measures. (#398)
- **The media badge on round label art is back in its usual corner.** #398
  had moved it in onto the label; it stays where it is on every cover. (#399)
- **Soundeo search results show their cover, label and year straight away.**
  They used to stay blank until a card was expanded and its release page
  fetched, although the search page already names all three for every
  result. (#396)
- **A saved mask preset reads as a name over its mask, not a boxed chip over a
  line that scrolls sideways.** Styles shared with the other preset lists put
  a border around the name and stopped the mask from ending in an ellipsis,
  so the menu scrolled horizontally — most visibly right after saving the
  first one, before the pointer moved. (#395)
- **A code comment no longer names another tagging application.** (#393)
- **The built-in FTP format preset keeps parentheses.** It replaced every
  character outside letters, digits, `.`, `_` and `-`, so `(as 5606) (1996)`
  lost its brackets; parentheses are safe everywhere and carry catalogue
  numbers, years and remix names. A chain that already holds the preset's
  rules keeps its own copy — add the preset again to pick this up. (#390)
- **The transform dialog's rule cards no longer jump narrower under the
  pointer.** Right after opening, the cards ran up to the close button; the
  first time the pointer crossed them they shrank by the scrollbar's width,
  because the dialog was laid out without its scrollbar and then again with
  it. The scrollbar is now part of the first layout. (#389)
- **The transform dialog's scrollbar no longer covers the rule cards.** On
  macOS it is drawn over the content, and hovered it widened into a track
  that hid the cards' right border, the end of the replace-with fields and
  the Clear rules button. It now sits in the dialog's own margin, with the
  content still lined up under the close button, and the dialog is a little
  wider (620px → 680px). (#387)
- **RENAMER's button names what it previews from the moment the app
  starts.** With "Also move or copy into a different folder" left on from
  the last session, it read "Preview rename" after launch while actually
  previewing a move or copy — the startup translation pass rewrote the
  label from a fixed key. (#386)
- **A job's wand rules now clean the folders a mask creates, not just the
  file name.** A RENAMER mask that sorts into a subfolder used to come out
  as `Various - La Bush … (1996)/101_the_x_factor_-_desert_rain.mp3` under a
  lower-case-and-underscores chain — capitals and spaces in the folder,
  underscores in the name. The folders the mask made are now cleaned by
  the same rules as the name; the file's own folder and a destination you
  picked are never touched, since renaming those would file the tracks
  somewhere nobody chose. Carried folder extras follow the cleaned folder,
  and RENAMER's live example now shows exactly what the mask produced —
  the part below the file's folder or the destination — instead of the
  last few path segments. (#384)
- **A job's wand rules no longer drop the folder a rename or reorganize
  proposes — or turn a copy into a move.** Running a rule chain over a
  staged rename/move plan kept only the proposed file *name* and rebuilt the
  target beside the source, so a rename into a subfolder or a move to
  another destination lost its folder. With a chain that writes names the
  way the files were already named (lower case, underscores), most cleaned
  names then matched the current ones and silently left the plan: a
  15-track RENAMER preview came back as "3 to apply". The same step
  hard-coded `copy` to false, so a copy became a move of the originals once
  a chain ran, and it dropped "tidy up empty folders" and the folder extras
  a move carries. The folder, copy/move, pruning and extras now survive the
  chain, which only cleans the name; RENAMER's live example runs through
  the same chain as Preview and says so ("incl. N rules from the wand"), so
  the two can no longer disagree. (#383)
- **The "Preview edits" button's label wasn't vertically centered.** It sets
  a fixed height and zero vertical padding but, unlike every other
  fixed-height control in the app (the icon buttons, the diff action bar's
  buttons), never paired that with flex centering — so the label followed
  normal text flow instead of centering in the box, sitting closer to the
  top with more space below than above. (#370)
- **Every mode panel now reserves the same scrollbar gutter ONLINE's did,
  so its right-edge inset stops drifting with content length.** #370 only
  matched ONLINE's own search-header to its own results list, via a
  scrollbar width measured once in JS. The other modes' panels share a
  different element (`.mode-col`) that never reserved a gutter at all —
  flush with the settings icon while short, pulled back once a mode's
  content grew enough to actually show a scrollbar. `.mode-col` now
  reserves it unconditionally with plain `scrollbar-gutter: stable`, and
  ONLINE's header matches its results list the same way instead of a
  JS-measured width kept in sync by hand — which the JS side no longer
  computes at all. (#371)
- **ONLINE's "Load more results" button no longer sits half-clipped against
  the panel edge at the app's default window size.** It lived as the last
  item inside the scrolling results list, so whenever a search's results
  overflowed by less than the button's own height — the common case at
  1280×800 — the unscrolled view sliced it roughly in half instead of
  showing a normal list simply continuing off-screen. It's now pinned as
  its own footer below the results, the same way `.online-head` is pinned
  above them, so it's always fully visible; only the cards scroll. (#372)
- **That pinned footer's right edge now lines up with the search toolbar
  and the cards above it.** Pinning it outside `.online-scroll` (#372) left
  it without the scrollbar gutter `.online-head` and `.online-scroll` both
  reserve, so its border and centered button sat wider than everything
  above. It now reserves the same gutter they do. (#373)
- **Every mode panel's right edge now actually lines up with the topbar's
  own controls above it (the settings gear, the re-read icon), not just
  with each other.** #370–#373 each kept the side panel internally
  consistent, but every `scrollbar-gutter: stable` they added reserved real
  space that was never accounted for against the topbar — by the time all
  four had landed, ONLINE sat 36px in from the window edge and every other
  mode sat 25px in, against the topbar's plain 14px. A first attempt tried
  subtracting the reservation's assumed width back out of the padding, but
  that assumption (11px, matching our own custom-styled scrollbar) was
  wrong: measured directly in the real app rather than the Chromium mock
  that happened to hide this, WKWebView's `scrollbar-gutter: stable`
  reserves its own, wider platform-default metrics regardless of our
  `::-webkit-scrollbar` styling — wider than the 14px budget it was being
  subtracted from, which floors at 0 and leaves a permanent residual gap no
  retuning could close. `.mode-panel`, `.online-head` and `.online-scroll`
  drop `scrollbar-gutter: stable` entirely and use a plain, constant 14px
  inset instead; a real scrollbar showing still shifts content by its own
  width, same as before #370, but only while it's actually showing, far
  rarer than the permanent misalignment `stable` caused everywhere, all the
  time. Verified by pixel-scanning real screenshots: the topbar's controls
  and every mode's own content land on the identical coordinate. (#374,
  #375)
- **The recent-folders dropdown now stretches to the path box's own width**
  instead of shrink-to-fitting its own rows (min 260px, capped at 520px) —
  the box it hangs off is most of the top row's width, so the menu read
  narrow and off-center under it, eliding folder names it didn't need to.
  (#376)
- **The overlay-titlebar brand mark's vertical center now actually lines up
  with the traffic lights' center**, instead of reading slightly low next
  to them — `align-items: center` centers the wordmark's full line box,
  descender included, but "tagrex" has only one (the g), so most of the
  glyphs sit above the baseline and the box read lower than the mark's own
  optical center. Nudged up in stages (an initial full correction read as
  overcorrected; splitting the difference then undershot), verified the
  last time by reading the lights' true center from the Accessibility API
  and overlaying it on a real screenshot rather than guessing at either
  end. macOS only. (#378, #379, #381)
- **The status bar no longer shrinks by ~19px when no track is loaded.** It
  sized to its content, and the icon-only "stand-in" play button shown with
  nothing loaded is a good deal shorter than the full title/waveform row
  shown once something is — the whole footer visibly shrank the moment a
  track's row disappeared, reading as the window itself flexing rather than
  content coming and going. The bar now reserves the full row's height
  unconditionally. (#380)

### Removed

- **The SwiftUI native-shell spike and its C bridge (`crates/ffi`).** The spike
  isn't being continued; what it proved — the backend as its own crates
  (`tagrex-commands`, `tagrex-core`, `tagrex-player`) behind a thin app — stays.
  The bridge had no other user and had to mirror every new command. The spike
  is kept as the `archive/spike-swiftui` tag. (#409)

## [0.18.0] - 2026-09-14

This release adds two more Online metadata sources — Bandcamp and Soundeo — for
the underground and self-released electronic music that is on none of Discogs,
MusicBrainz or Beatport; search or paste a release URL and the tags, tracklist
and cover come across. It also overhauls AIFF: TagRex now writes the AIFF tag and
cover itself instead of through the tag library, whose AIFF writer left files
unplayable and dropped the cover on a second edit — so covers now survive any
number of edits, the malformed AIFFs some stores ship repair themselves, and a
write that can't land says so instead of silently doing nothing. And a mask you
reach for often can now be saved as a named preset and dropped into any mask
field with a click.

### Added

- **Mask presets.** A mask you use often — a rename pattern, a FROM NAME reader,
  an export name — can be saved under a name and dropped back into any mask field
  with a click, instead of being retyped each time. One shared pool across
  RENAMER, reorganize, FROM NAME and EXPORTER, since the mask vocabulary is the
  same everywhere; it saves next to the transform action groups and persists
  across restarts. A presets button sits beside the placeholder-reference button
  on every mask input. (#360)
- **Soundeo as a metadata source.** A fifth Online source, alongside Bandcamp,
  for electronic releases missing from the other providers. No API, so it reads
  the search results page and the album page's info table (Release, Artists,
  Label, Styles, Date, Catalog #), with the cover and URL from OpenGraph tags and
  the tracklist from the page's track rows. Pasting a release URL imports it
  directly. Artist, title, year, genre, label, catalogue number, tracklist with
  durations and a large cover come through; BPM and key aren't on Soundeo. In its
  own isolated crate. (Traxsource, the third store considered, is blocked by a
  Cloudflare bot-wall and isn't attempted.) (#355)
- **Bandcamp as a metadata source.** A fourth Online source, for releases that
  are on none of Discogs / MusicBrainz / Beatport — common for underground and
  self-released electronic music. Bandcamp has no public API, so the provider
  reads structured data the site serves rather than scraping markup: search goes
  through Bandcamp's own autocomplete endpoint, and a release is read from the
  album page's embedded `data-tralbum` and `application/ld+json` blocks. Pasting
  a Bandcamp release URL into the search box imports it directly. No token
  needed. Artist, album, year, genre, tracklist with durations, cover and format
  come through; ISRC, BPM, key, catalogue number and label aren't on Bandcamp
  and are left empty rather than guessed. In its own isolated crate, so a
  Bandcamp markup change can only break this one provider. (#354)

### Fixed

- **Bandcamp search cards show their cover thumbnail again.** A Bandcamp result's
  collapsed card showed only the placeholder until it was expanded, because the
  thumbnail URL taken from the search endpoint was missing the prefix the image
  CDN requires and 404'd. The thumbnail is now built from the release's art id,
  like the full cover, so it loads on the collapsed card. (#359)
- **AIFF cover art and repeated edits are reliable now.** The tag library's own
  AIFF writer left a run of empty chunks after the tag on a rewrite, which made
  the built-in player refuse to play the file (other players tolerated it) and,
  on the *next* edit, dropped the embedded cover — sometimes wiping the tags.
  TagRex now writes the `ID3` chunk into the AIFF itself instead of going through
  that writer: the audio is kept byte for byte, an existing tag is replaced, junk
  is dropped, and no padding is reserved — so the cover survives any number of
  edits and the file stays playable. (#358)
- **A tag write that doesn't persist now reports an error, not success.** On a
  structurally broken container — an AIFF whose chunk chain is severed after the
  audio by junk another encoder appended — the tag library accepted the write and
  kept none of it, so an edit looked applied in the preview and then reappeared
  unchanged on the next read. Every ID3v2 write is now verified, and a write that
  didn't land fails loudly instead of pretending. (#356)
- **Malformed AIFF files can now be tagged.** The AIFF exports some stores ship
  (Bandcamp among them) append junk past the standard chunks — a chunk claiming
  to be larger than the file, a dangling ID3 tag — which every parser reads but
  none can rewrite, so tags silently wouldn't stick. When a write to an AIFF is
  found not to have landed, the container is repaired once: the valid leading
  chunks through the audio are kept byte for byte, the unreadable trailing junk
  is dropped, and the write retried. A healthy AIFF is never touched. (#357)

## [0.17.0] - 2026-09-13

This release closes a data-corruption bug: editing an MP3 whose embedded cover
was stored unsynchronised could leave the whole file unreadable, and a Clear
tags run hit three of a user's files this way — the write now clears that flag,
and files already broken by it are recoverable. It also adds a `%position%`
rename token that carries a vinyl side position (like `A1`) from both an online
import and the manual side → disc split, so a track can be named by its side
(`%disc%$lower(%position%)` → `1a1`). The rest is interface polish: a two-row
top bar with the folder path on its own line, multi-row drag reordering, chrome
that no longer text-selects, mask inputs in the UI font, and a batch of
Online-panel fixes.

### Added

- **`%position%` — the release track position in a rename mask.** An import now
  stores the provider's raw position (a vinyl side + number like `A1`, or a
  `1-05`) in a portable `POSITION` tag, and the new `%position%` placeholder
  renders it. So a vinyl track can be named `1a1_…` with
  `%disc%$lower(%position%)`, where before only the numeric `%disc%%track%`
  (`101`) was possible. Written only when the position carries more than a plain
  number — a bare ordinal is just the track number — and it is one of the import
  fields, so it can be turned off. Render-only, like `%side%`: there is no
  reliable way back from a filename. (#352)

### Changed

- **The manual vinyl split now keeps the raw position too.** GENERATOR's
  *Vinyl sides → disc* splits a value like `A1` into a track number plus a disc,
  and until now discarded the `A1`. It now also stores it verbatim in the same
  `POSITION` tag an import fills, so `%position%` renaming works for hand-split
  files exactly as it does after an online import — the two paths to the same
  state no longer disagree. (#353)
- **Mask and pattern inputs use the UI font, not monospace.** The rename mask,
  the reorganize folder pattern, the FROM NAME mask and the EXPORTER mask / file
  name were set in the bundled monospace to align `%placeholders%`; it read as
  out of place, and the placeholder reference already makes tokens discoverable.
  They now match the rest of the interface. Filesystem-path displays (e.g. the
  reorganize destination) stay monospace — they read as paths, not patterns.
  (#351)
- **The folder path has its own row in the top bar.** It shared the top row with
  the mode tabs and the action buttons, so a long folder name truncated early and
  crowded the tabs — forcing icon-only labels and reshuffling the buttons as the
  window narrowed. The path now sits on its own full-width row below the tabs,
  with the library actions (open, re-read) beside it, while the tabs and the
  app-level actions (panel toggle, undo, settings) keep the top row. Costs one
  row of height, buys a readable path and a stable top row. (#343)

### Fixed

- **Dragging a multi-row selection moves the whole selection.** Reordering by
  dragging a selected row moved only the row actually grabbed, leaving the rest
  of the selection behind to be dragged one by one. When the grabbed row is part
  of the selection, all selected rows now move together as a block, keeping their
  relative order; dragging an unselected row still moves just that row and leaves
  the selection alone. (#349)
- **Interface chrome is no longer text-selectable.** The mode tabs, panel labels,
  headings and column-header labels could be selected with a click-drag, painting
  a stray native highlight that was never useful. Selection is now off across the
  shell (as it already was in the file table) and stays on where text is meant to
  be copied — inputs, editable cells, and value/path displays. (#350)
- **Editing a file with an unsynchronised cover no longer poisons it.** A frame
  the model carries over untouched (a cover, cue-point/loop blobs, ratings,
  foreign-language lyrics) kept its per-frame flags — and a frame flagged
  *unsynchronised* was written flag-set but with a plain payload, because the tag
  library reads unsynchronised data but never re-applies it on write. The next
  read then rejected the contradiction and the whole file became unreadable
  ("couldn't read tags — file left untouched"). Carried frames now have their
  unsynchronisation flag cleared before writing, so they go out plainly. Files
  already broken this way are recoverable — only the frame's flag byte was
  wrong, the payload is intact. (#348)
- **A plain click below the table clears the selection.** The counterpart to
  ⌘/Ctrl+A: a plain click in the empty area under the rows (or a windowing spacer)
  now deselects, like a file manager. Clicks on rows, group headers, checkboxes
  and the column header keep their behaviour; a modified click keeps the
  selection. (#346)
- **⌘/Ctrl+A selects all rows instead of text-selecting the whole UI.** In the
  file table the browser's own select-all fired and highlighted every label on
  the page; it now selects every row the table lists (or, while diffing, the whole
  apply scope), and leaves text fields their own select-all. (#345)
- **The Online import button no longer overlaps or truncates the title.** The
  button, absolutely positioned over the header row, sat in the vertically-centred
  text band and ran under a long artist/title. It moves to the card's top-right
  corner (the caret drops to the bottom-right), out of the text band — so the
  title and meta keep their full width and only the short top lines clear it.
  (#344, #347)
- **The Online count label names the medium, not always "discs".** A multi-cassette
  set read "N tracks · 3 discs"; the unit is now chosen by media kind — cassettes
  for a cassette set, discs for CD / vinyl / LP (a vinyl record is a disc). Digital
  releases still show no such count (#337). (#341)

## [0.16.0] - 2026-09-07

This release sharpens the Online panel. The media-type badge gets a visual pass —
a larger glyph on a dark, rounded scrim — with a LAB switch to trial whole icon
families (Phosphor, Tabler, Bootstrap) before settling on one, and the tracklist
now groups a release into its labelled sub-sections (a boxed compilation, a
multi-disc set). Several disc-count bugs are fixed along the way: a 2×LP shows its
`×2`, digital "File" releases no longer read their file count as discs, and the
import stops writing a bogus DiscTotal for them. Under the hood, the command
layer, the preview player and the native-shell bridge move into their own crates,
so a second interface can drive the whole backend without linking a browser
engine — groundwork the app itself doesn't feel.

### Added

- **A LAB switch for the Online media-glyph family.** Settings › LAB › Media
  glyphs picks the icon family that draws the media-type badge on the Online
  cards — the shipped hand-drawn set, an "Ours+" variant (Tabler vinyl + a smaller
  CD centre), Phosphor (thin / light / regular), Tabler, or Bootstrap Icons —
  switching live and remembered per browser. The external families are MIT-licensed
  (texts in `assets/THIRD-PARTY-ICON-LICENSES.md`); the glyph SVGs are inlined in
  `app/ui/js/mediaglyphs.js`. Experimental — a way to settle on a family. (#340)
- **The Online tracklist shows a release's sub-sections.** A Discogs tracklist
  `heading` — a disc name, or one sub-release of a box/hard-drive compilation that
  bundles many under their own headings — and a MusicBrainz medium title were
  dropped, flattening a clearly sectioned release into one list. The providers now
  carry the section each track belongs to (filled from the nearest preceding
  Discogs heading, or the MusicBrainz medium title), and the tracklist renders a
  labelled band before each run of tracks, mirroring the file table's folder group
  band. Display-only — the section is never written to a tag. (#328)
- **A Cassette option in the Online media filter.** The search's media-type
  filter offered CD / Vinyl / LP / File but no Cassette, so cassette releases
  could not be filtered to, even though `mediaKind` already classifies
  cassette / tape. Added a Cassette `<option>` to `#search-format` and a
  `media.cassette` string to the en/ru/uk catalogues. (#322)

### Changed

- **A cleaner app icon at small sizes.** At 16 / 24 / 32 px the eighth-note
  cutout blurred into the tag hole and read as noise; those sizes now use a
  note-less tag silhouette (`assets/icon-small.svg`), while everything ≥ 48 px
  keeps the detailed mark. Applied to the Windows `.ico` (16/24/32 frames), the
  macOS `.icns` (16 and 32 px) and the standalone 32 px PNG, composed from both
  sources by `assets/gen-icons.sh` (with `pack-ico.py`). The favicon variant
  waits for a site to publish it to. (#67)
- **The Online media badge is a rounded rectangle, not a capsule.** #334 gave it
  a full-capsule radius to mirror the SwiftUI stand's `Capsule()`; the Tauri UI's
  shape language is rounded rectangles — the cards and the catalogue-number pill —
  so the badge now uses `--radius-sm` like them, keeping the dark scrim, white
  16 px glyph and count. (#335)
- **The Online media badge is a dark scrim.** Following #333, the media-type
  badge moved from an 18 px glyph on a solid light pill to a 16 px glyph on a
  dark translucent fill with a white glyph — after the SwiftUI stand's badge — so
  the cover art reads through and the glyph stays legible over light, dark and
  busy art alike. (#334)
- **The Online media-badge glyph is larger.** The media-type glyph in the cover
  badge was drawn at 10 px with a 10 px disc-count; on the same 72 px cover it now
  matches the SwiftUI stand at 18 px with a 12 px count, and the badge height
  follows the glyph. The glyph geometry (the shared 16-unit SVGs) is unchanged. (#333)
- **The command layer is a crate of its own.** It sat in the same crate as the
  desktop shell, which also carries the webview stack and the audio backend, so
  everything the app can do was reachable from that one shell and nothing else.
  It moves to `crates/commands` unchanged — no behaviour, no signatures, no
  logic — which is what lets a second interface call the same backend without
  linking a browser engine to do it. Nothing about the app changes. (#272)
- **The preview player is a crate of its own.** `player.rs` — the rodio Sink on
  its own thread and the waveform decoder — moves to `crates/player` so the
  native shells can drive playback, the same reason the command layer moved
  (#272). The rodio audio backend rides with it. Pure relocation; nothing about
  the app changes. (#296)
- **The native-shell bridge dispatches into the command layer.** `crates/ffi`
  had three hand-written functions, each reimplementing a slice of the app
  against the core. It becomes a session — open a library, then invoke commands
  by name — over the same `App` and the same DTOs the desktop shell uses, so a
  shell reaches the whole synchronous surface (every `preview_*`, the change
  plan, Apply, Undo, the exporters, duplicates, field locks) instead of a
  hand-copied fraction. Nothing about the app changes. (#293)
- **The native-shell bridge reaches the online sources.** The session gains a
  provider hub, and the dispatcher gains `provider_search`,
  `provider_fetch_release`, `provider_fetch_image` and `save_release_images` —
  synchronous forwards, no runtime, since the provider crates use blocking HTTP.
  A shell can now search a source, pull a release, and save its cover next to the
  tracks. Nothing about the app changes. (#294)
- **The native-shell bridge reads and writes settings.** The session remembers
  its config dir, and the dispatcher gains `load_settings`, `save_settings`,
  `saved_discogs_token` and `save_discogs_token`. Saving applies the settings
  live — proxy and rate limit to the hub, ID3 revision and the rest to the open
  library — so a proxied, rate-limited, token-authenticated Discogs search is now
  drivable from a shell. Nothing about the app changes. (#295)
- **The native-shell bridge drives the player.** The session gains a `Player`,
  and the dispatcher gains `player_play`, `player_set_next`, `player_pause`,
  `player_resume`, `player_stop`, `player_seek`, `player_set_volume`,
  `player_status` and `waveform`. The device opens lazily on the first play, so
  opening a session touches none. A shell can now play a track, read its state,
  and draw the seek bar. Nothing about the app changes. (#297)
- **The native-shell bridge signs in to Beatport.** The dispatcher gains
  `beatport_begin` (scrape the client id, build the authorize URL),
  `beatport_complete` (exchange the redirect's code, persist the session),
  `beatport_status`, `beatport_logout` and `beatport_token` (refresh on expiry).
  The interactive browser half stays with the shell, done natively. This
  completes the command surface for the shells. Nothing about the app changes.
  (#298)

### Fixed

- **The import no longer writes a bogus DiscTotal for a digital release.** The
  Online import sent `disc_total` unconditionally, but for a digital release
  Discogs states the file count there — so a 4-track "File, FLAC, EP" would have
  written `DiscTotal = 4` onto every file. It is now sent only for physical media
  (the same guard as #337); `track_total` is unaffected. (#339)
- **The top-bar icon buttons keep their square in a narrow window.** They set a
  fixed 28×28 but no `flex-shrink`, so when the top bar overflowed the flex row
  squeezed them below their size (≈26 px) instead of truncating the folder-path
  box, which is what should give way. `button.icon` is now `flex: none`; the path
  box (with its ellipsis and min-width) absorbs the shrink. (#338)
- **The Online media badge no longer counts digital files as discs.** After #336
  honoured `disc_total` for the `×N` badge, digital releases over-counted: Discogs
  states the FILE count as the format quantity for a `File` release, so a 4-track
  "File, FLAC, EP" read as 4 discs and a hard-drive compilation as thousands.
  `disc_total` is now honoured only for physical media (CD / Vinyl / Cassette),
  which `mediaKind` already tells apart. (#337)
- **The Online media badge now shows the disc count on a multi-record vinyl set.**
  The `×N` count was derived only from `1-…`/`2-…` track positions (multi-disc
  CDs), so a 2×LP — numbered by side letter (A1, B2, C1, D3) — showed the vinyl
  glyph with no `×2`, even though the release states two records. `discCount` now
  also honours `release.disc_total` (which the provider fills from the Discogs
  format quantity). (#336)

## [0.15.0] - 2026-09-05

This release is a visual pass over the workspace. The top bar absorbs the mode
tabs to give the file table back a whole row, folder-group headers and the
online tracklist read more clearly, and the preview player grows up — a
now-playing cover, a grouped transport with an emphasised play/pause, and a bar
that belongs to the file table instead of stretching under the side panel. The
online results drop the Grid layout that only ever collapsed back to the list,
a dragged panel width is remembered between sessions, and an open folder's name
no longer vanishes from the path when you switch language.

### Changed

- **The file table starts one point larger.** The first-run default size is now
  11px instead of 10px — a touch more legible out of the box while keeping the
  dense, information-first character. The Settings › Display control (10–20px)
  is unchanged, so anyone who prefers it tighter drags it straight back to 10.
- **The mode tabs moved up into the top bar.** TAGGER / RENAMER / GENERATOR /
  DEDUPLICATOR / EXPORTER used to sit in their own row below the top bar; folding
  them into it — beside the brand, with the folder path to their right — gives
  the file table that whole row back. On a narrow window the tab labels still
  drop to icon-only before anything crowds, and the path keeps a usable width.
- **Folder-group headers read as a section band.** A group row was set apart only
  by its bold text; it now carries a faint accent wash, thin accent hairlines
  above and below, and its folder name in the accent colour, so the boundary
  between one folder and the next is obvious in a dense table. The wash stays well
  below the selection tint, so a group is never mistaken for a selected row.
- **The artist stands apart from the title in the online tracklist.** In a
  release's track list the artist was grey next to the title; it now takes the
  accent colour, so a various-artists release scans at a glance — title in the
  text colour, artist in green. The dot between them stays neutral.
- **The transport controls read as one cluster.** The player's prev / play-pause
  / stop / next / repeat glyphs are grouped tightly instead of spread evenly
  across the bar, and play-pause now leads them with an accent fill rather than
  looking like one more flat glyph — so the primary control is obvious and the
  row reads as a player.
- **The panel width you drag is remembered.** Dragging the divider between the
  file table and the mode panel used to reset to the default on the next launch;
  the chosen width now persists across sessions. A window too narrow for it still
  shrinks it to fit, and widening the window later brings the full width back.

### Added

- **The player shows the cover of what's playing.** A small thumbnail of the
  current track's embedded front cover now sits at the head of the player bar, so
  the bar reads as a player at a glance. A track with no embedded art leaves the
  slot empty (reserved, so the transport never shifts); the cover follows every
  track change, including gapless auto-advance.
- **The player belongs to the file table now.** The player and its waveform used
  to stretch the full width of the window, running under the side panel; they now
  sit in a left zone that tracks the table's width, so the waveform ends where the
  table does. The selection count moved under the panel — pinned to the panel's
  left edge, with Preview edits at the right — leaving the player its own clean
  strip. In the player, the controls lead: transport, volume, then the cover, then
  the title and waveform.

### Fixed

- **The player now actually shows a track's embedded cover.** The now-playing
  thumbnail was reading covers through the wrong call and never found a track's
  own art, so it always fell back to the placeholder; it now reads the embedded
  front cover the same way the editor's cover well does.
- **The open folder's name survives a language change.** Switching language with
  a folder open could leave the path indicator reading `…/parent/No folder open` —
  the static-text pass overwrote the folder name with the placeholder. The name
  is dynamic again and the indicator repaints on a language change, so it keeps
  the real folder (and the empty-state placeholder still localizes).

### Removed

- **The online results Grid layout is gone.** The List/Grid toggle offered a
  cover-wall view that collapsed straight back to the list — expanded on the
  clicked release — the moment you touched a tile, so it never really was a
  second way to work. List (with per-card expand) is now the single layout, and
  the toggle, the tile rendering and its cover-fetch path go with it.

## [0.14.0] - 2026-08-23

This release is about the words. The interface no longer speaks only English:
strings live in per-language catalogues that Russian and Ukrainian fill in
full, and the text the backend composes — every failure, every plan
description, the whole placeholder reference — now travels as a code and its
values, so it reads in the language of the day rather than the one it was
written in. EXPORTER gained range alongside it: a CUE sheet out of the file
list, and a playlist that can come out one per folder or per album. Two fixes
close the release — a message that stopped repeating the path already on
screen, and exported paths that now survive being carried to another platform.

### Added

- **The interface can speak Russian, starting with EXPORTER.** Settings ›
  Display gains a **Language** control — Auto, English, Русский — beside the
  theme, and it switches live. The machinery is in place for the rest of the
  app: strings live in per-language catalogues, a missing entry falls back to
  English rather than showing a blank or an identifier, and counts are worded
  through the language's own plural rules, so Russian gets 1 трек / 2 трека /
  5 треков without any call site knowing how many forms a language has. EXPORTER
  is translated in full as the first panel; everything else still reads English
  and will follow.
- **RENAMER, GENERATOR and DEDUPLICATOR speak Russian too.** Their headings,
  hints, controls, tooltips and messages join EXPORTER in the catalogues —
  including the counts in the panel headings, which now agree properly:
  «3 файла», «5 файлов», «21 файл».
- **TAGGER speaks Russian, and so do the field names.** Its three sub-tabs —
  ONLINE, EDITOR, FROM NAME — join the rest, and with them the tag field names
  themselves: the table headers, the column picker, the grouping menu and the
  field editor all read Исполнитель, Название, Альбом, and rename together when
  the language changes.
- **The chrome around the panels is translated too.** The top bar, the mode
  tabs, the table toolbar, the status bar and player, the drop cue, both context
  menus, the dialogs and the whole settings sheet. `plural()` — two English
  forms and no way to ask for a third — is gone from every module that shows a
  count to a person.
- **The interface is Russian end to end.** Cover art, the online source with
  its search and matching report, the columns menu, the rule chain, the player
  and the settings actions were the last of it — 471 keys, English and Russian
  in step. What still answers in English is the text composed in Rust: the
  errors, the placeholder reference and the plan descriptions, filed as its own
  work.
- **What a change was called is translated too, and stays translatable.** A
  plan described itself in English composed in Rust — and that description is
  written into the undo journal, so it would have frozen each row in whichever
  language was active when the batch ran. A plan now carries a code and its
  values beside the English, the interface renders it in the language of the
  day, and the journal keeps both. A batch recorded by an earlier build shows
  the English it was written with; nothing is guessed from the prose.
- **Failures are translated too.** Every message the backend can fail with —
  53 of them, from a mask that will not parse to a folder that is not there —
  now travels as a code and its values instead of a finished English sentence,
  and reads in the chosen language. Where a failure comes from outside the app
  (the operating system, the tag backend, SQLite) the class is translated and
  the detail stays in the words its author wrote, which is what a bug report
  needs.
- **The placeholder reference reads in your language.** The help behind the
  **?** beside every mask field — what each of the 78 placeholders and functions
  does, and the headings they sit under — is translated, and the filter searches
  the translated text. A function keeps its signature, which is grammar rather
  than prose. With this the interface is Russian end to end: nothing a user
  reads is composed in English any more.
- **The interface speaks Ukrainian.** A third catalogue joins English and
  Russian — all 636 keys, from the panel headings to the placeholder reference
  and the failures composed in Rust — and Settings › Display gains
  **Українська** beside them. Auto picks it up from a system set to Ukrainian.
  Counts go through the language's own rules, so it reads 1 трек / 2 треки /
  5 треків. The test that keeps the catalogues in step now reads the catalogue
  directory instead of naming the languages, so a fourth one is checked without
  the test having to be edited.
- **The language control reads Auto · English · Українська · Русский.** The two
  Cyrillic catalogues sat in the order they were written rather than in one a
  reader can see.

- **A CUE sheet is an export format.** EXPORTER offers it beside the playlist,
  CSV, HTML, XML and the mask report: the selection becomes one sheet with a
  `FILE` per track, each starting at `INDEX 01 00:00:00`, which is the shape a
  folder of separate tracks takes. Paths are relative to the sheet, the way the
  playlist's already were. Tracks are numbered by their position rather than by
  their track tag, since the format requires them to ascend and a selection can
  hold gaps or repeats. The `ISRC` line is written only when the field really
  holds one — real files keep catalogue numbers and notes in there, and that
  command takes a bare code, so an unchecked value would spill across the line.
- **One playlist per folder, or per album.** EXPORTER's playlist format gains a
  **One per** choice: leave it at *Selection* for the single list it always
  wrote, or pick *Folder* or *Album* to get one apiece. The file-name field
  becomes a name mask when you do — `%foldername%.m3u`, `%album%.m3u`, or
  anything else the mask language renders — and the files land in the library
  root beside every other export, with entry paths still relative to it. Two
  groups that render the same name get numbered rather than one overwriting the
  other, and a mask that renders to nothing falls back to the folder's name.

### Fixed

- **A message stops repeating the path the window is already showing.** Opening
  a folder raised a toast carrying the whole absolute path — two lines of it,
  three quarters of the width — while the path field above the table had just
  been filled with the same string and keeps showing it. The messages that
  named a path name the folder now, which takes the widest of them from 802 to
  183 pixels and back onto one line. The box is capped rather than free to
  claim 80% of the window, and it runs at the size of the chrome around it
  instead of carrying the largest type in the interface; a long error still
  wraps and stays whole, since a message worth reading is worth its second
  line.

- **An exported playlist survives being copied to another machine.** Entry
  paths were written with the platform's own separator, so a playlist or CUE
  sheet produced on Windows said `Ambient\a.flac` and stopped resolving the
  moment the folder travelled to a Mac or a Linux box — which is the whole
  point of the entry being relative. Every exported relative path is written
  with `/` now, which resolves in both directions. A file name that genuinely
  contains a backslash — legal on Unix — keeps it, since the segments are
  joined rather than the string patched. Absolute paths, written when a track
  lives outside the opened library, keep the platform's spelling: that entry
  does not travel anywhere, and rewriting it would only break it at home too.

## [0.13.0] - 2026-08-22

This release opens the app from outside itself. A folder can be handed to TagRex
by the file manager — Finder's **Open With**, the Dock icon, a folder dropped on
the executable, a second launch — where before it could only be typed in, browsed
to, or dropped on a window that was already up. That needed a file association
the bundle had never declared, and on macOS an Apple Event rather than the
command line this had always been described as.

The correctness fix underneath matters more to anyone whose files carry lyrics:
every save wrote a second `USLT` frame beside the one the file already had, so a
file stated its lyrics twice and typing into the field reached only the copy a
reader might not pick. It writes one frame now, in the language the file used.
The rest is the project's own record catching up — a release page takes its text
from this file instead of going out as a list of downloads, the seventeen that
had already shipped were filled in, and 0.5.0 has a section again after its
heading was renamed away when 0.5.1 was cut.

### Added

- **A folder can be handed to TagRex by the file manager.** Dropping one on the
  open window has worked for a while; starting the app *with* one did not —
  Finder's **Open With**, the Dock icon, a folder dropped on the executable, a
  second launch. All of them now open that folder, through the same path a drop
  takes. macOS does not pass it as an argument, which is what made this look
  like a command-line feature: a double click arrives as an Apple Event, so
  both routes are handled, and the bundle declares the association it needs to
  appear in **Open With** at all. Folders are what TagRex asks to open; for
  audio files it registers as a secondary handler only, so it never takes the
  double-click away from whatever plays them. A second launch on Windows and
  Linux loads its folder into the window that is already open instead of
  starting another copy — on macOS the system already does that.

### Fixed

- **A release page says what changed.** Every release so far was a list of files
  and nothing else: the body was empty on 0.10.0 through 0.12.0, while
  `CHANGELOG.md` carried a written section for each of them. The release
  workflow takes the body from that section — the words it was written in,
  rather than a generated list of commit subjects — and the four that went out
  without one have been filled in.
- **The other thirteen release pages say what changed too.** Filling in the
  bodies stopped at the four newest, so every release from 0.1.0 to 0.9.0 was
  still a list of files while `CHANGELOG.md` held a written section for each.
  All of them now carry that section. 0.5.0 needed its own handling: its
  heading had been renamed rather than superseded when 0.5.1 was cut, so its
  entries live under 0.5.1's heading in the current file and its page was
  filled from the file as it stood at its own tag — leaving 0.5.1's page the
  one fix it actually shipped, instead of the two repeating each other.
- **0.5.0 has a section again.** The file went from `[0.5.1]` straight to
  `[0.4.0]`: when 0.5.1 was cut, 0.5.0's heading was renamed to the new number
  instead of a new section being opened above it, so a whole release — a third
  metadata source, the tempo and label write fixes — was filed under the patch
  that followed it, and 0.5.0 itself had no record at all. The two are split
  back apart, each holding what it shipped. Every version's section and its
  release page now say the same thing. The other twelve tags were checked for
  the same mistake and are clean.
- **A file with lyrics keeps one copy of them, and an edit reaches it.** Lyrics
  have no field of their own — they arrive through the custom-field catch-all,
  under the frame's own name — so the model held the text while the language
  and description that identify an ID3v2 lyrics frame stayed behind. Every save
  wrote a second frame under `XXX`, "undefined", beside the one the file already
  had, and left the original in place: the file stated its lyrics twice, and
  which of the two a reader saw was luck. Typing into the field changed only the
  new copy. The value now lands in the file's own frame, keeping the language it
  was written with, and lyrics in a language the model never read are left where
  they are.

## [0.12.0] - 2026-08-20

This release is about the rule chains. They belong to the job now — importing a
release, reading tags out of a file name, renaming, and the general-purpose one
in GENERATOR each carry their own — and each runs as part of that panel's own
button instead of being a second press to remember. Every rule names the field
it acts on, so one chain can upper-case a catalogue number while title-casing
the titles, and the whole thing is set up in a dialog rather than in a panel
that took a third of the side column.

Two transform steps were fixed against the data they get pointed at rather than
the data they were written for: reading a romanization back into Cyrillic now
judges a value as a whole instead of turning an English title into half-Cyrillic
mush, and the key rule no longer reads *A Minor Detail* as a key and replaces it
with `8A`. The rest is the interface catching up with itself — the preview
player, the app's own tooltips in place of the platform's, and a long tail of
alignment, spacing and focus corrections — and the documentation catching up
with the app.

### Changed

- **The README says what version this is, and what the app can actually do.**
  The status line on the front page read `Status: 0.3.x` while the release was
  0.11.1 — the release checklist names the three files the version has to agree
  in and the README was not one of them, so eight minor versions went past it.
  It now tracks the release, and two claims under **Not yet** that had shipped
  long ago are gone: reading tags back out of a file name, which has been a
  TAGGER sub-tab for many releases, and multi-value fields. The tag block work
  — which containers a file carries, dropping one, converting between kinds and
  between the two ID3v2 revisions — was missing from the page entirely and now
  has a paragraph. The checklist gained the status line, so it moves with the
  version from here on.
- **`docs/architecture.md` describes the program that exists.** It was written
  before any code did and still read that way, so its predictions had gone
  stale: the duplicate finder and the "exotic" formats had come off the deferred
  list, scripting had arrived along the predicted line as saved chains plus a
  mask function language, the provider list was one short, and four of the five
  implementation steps were done. It also gained the two invariants a
  contributor needs before adding anything — a mask calling a function is
  render-only, and every plan returns through the one gate where field locks are
  enforced — plus the cover, export and matching modules, and the frontend and
  audio parts of the stack.

- **The view controls are glyphs, and the app draws its own tooltips.**
  Browse…, Presets, Columns and Groups each carried a word beside their icon
  while every neighbouring control in the same rows — refresh, collapse, undo,
  settings, the transport — was a bare glyph, so the labelled four were the
  widest things in the chrome and pulled the eye away from the button that
  actually changes files. The words are gone from those four only: everything
  that writes to disk keeps its label, because a control that touches files must
  never be a glyph to guess at. **Browse…/Open kept its state without its
  word** — the glyph is a folder while it offers to choose one and the import
  arrow while it offers to open what you typed, and the tooltip says which in
  words. The tooltip itself is new: the platform bubble takes about a second and
  is drawn by the OS, which is too slow and too foreign behind a control that
  has no other label, so this one is the app's own, appears after 400 ms, and
  covers the whole chrome — the bars, the mode tabs and the panels — rather than
  only the four buttons, since two tooltip styles in one row would be worse than
  either. It stays off the table, where the native bubble suits the cells.
- **The table's horizontal scrollbar stopped pretending to be a divider.** It
  runs the width of the window immediately above the status bar, in the same
  colour as that bar's own top rule, and on a table only a little wider than the
  window its thumb spans nearly the whole width — which is why it read as a grey
  strip belonging to the player rather than as a scrollbar. It is now thinner
  than the vertical one (9px against 11), lighter, and lifted off the bar. Still
  always visible: horizontal scroll is not obvious in a wide table, and an
  auto-hiding bar would hide the only hint that there are more columns.

### Fixed

- **The rule chain is set up in a dialog of its own.** Reaching it used to be:
  press the wand → a popover opens over the table → press **Groups** → a second
  popover opens over the first → find the group, press **Load**; and a click
  anywhere outside dismissed the lot. The popover also covered the very rows
  about to change. The wand opens a dialog instead, named for the job whose
  chain it is, with room for a dozen rules and the shelf to load them from; the
  side panel keeps its space for the mode's own work. Leaving that job closes
  the dialog rather than quietly retargeting what is being typed into it. In
  GENERATOR the block stays in the panel that owns it — that mode *is* the
  transform panel and has the room — and there is still exactly one of it, moved
  rather than copied, so the entry points cannot drift. The button carries **a
  dot while the job's chain has rules in it**, and the count in its tooltip:
  the chain runs on its own now, so whether one will is answerable without
  opening anything.
- **The name being parsed is a field of its own.** It sat on the first line of
  the same box as the values read out of it, in the same size and colour, so the
  subject of the operation and its result looked like one list — with the
  longest and least structured line in that list being the one that was not a
  result at all. It now sits above them in its own field, the way the pattern it
  is matched against sits above it.
- **Changing a chain shows its effect at once.** Set a rule, close the dialog,
  and the panel that owns that chain catches up without another press: FROM NAME
  re-reads the line-up under its pattern, and a plan already staged from FROM
  NAME or RENAMER is re-run — RENAMER has no read-out of its own, its staged
  diff is the example. Re-running is exactly what pressing the button again
  would do, which is what you would otherwise have to remember.
- **The FROM NAME read-out shows what the button will actually produce.** The
  live line-up under the pattern showed the raw extraction — `the_x_factor`,
  `desert_rain` — while the chain that turns underscores into spaces and
  title-cases them sat right there waiting to run. That was fine when the chain
  was a separate press; since it runs as part of **Preview tags**, the read-out
  was previewing values that would never be written. It now goes through the
  same chain, by the same path the real plan takes, so what is under the pattern
  is what lands in the table.
- **Key notation stopped eating titles.** The mode after a note letter was
  matched with `starts_with`, so anything beginning with *min* or *maj* counted
  as a whole key: **A Minor Detail** became `8A` and **A Major Reason** became
  `11B`. Harmless while the rule only ever ran on the Key field, and not
  harmless now that a chain can be aimed at every tag field. The mode must be
  one of the spellings the step actually models — nothing, `m`, `min`, `minor`,
  `maj`, `major` — and anything else means this is not a key. `Am`, `A min`,
  `A-minor` and `A major` are unaffected. The other rules were swept for the
  same shape and are clean: removing diacritics works off an explicit Latin
  table, so Cyrillic `Ё` and `Й` keep their marks; transliteration produces
  Latin from Cyrillic and cannot mix scripts; the case exceptions are a curated
  list that deliberately leaves out single-letter roman numerals.
- **Transliterate to Cyrillic decides once per value.** Requiring a trace of
  romanization left exactly one word converted in an English title —
  `la_буш_-_music_from_the_temple_of_house` — because `sh` is both an English
  digraph and the romanization of ш, and nothing *in that word* can say which.
  The value can: `music` and `house` were never Cyrillic, so the line is Latin
  that was always Latin. Now the whole value converts or none of it does, which
  also means a real romanization comes back whole — `Masha i Medved` converts
  including the words with no trace of their own, where before they would have
  stayed Latin. The cost, the same answer from the other side: a value mixing
  the two languages (`Zhuk remix`) is left whole rather than half-converted.
- **Transliterate to Cyrillic stopped mangling English text.** Run over tags
  read from an English file name it turned `desert rain` into `десерт раин` and
  left `music` and `house` in Latin — every bit of it the documented behaviour,
  because the rule asked only whether a word *could* be read back and most short
  English words can. It now asks whether the word *looks* romanized, by the
  traces the forward direction leaves for sounds Latin has no letter for — `zh
  kh ts ch sh shch yu ya yo iy yy` — so English text is left alone. The cost is
  stated rather than hidden: a romanized word made only of plain letters (`dom`,
  `Kino`, `na`) has nothing to recognise it by and is left alone too.
  Under-converting can be fixed by hand; a mangled library cannot.
- **A chain can be emptied in one go, and its kind picker stopped stretching.**
  Starting over meant one × per rule, each re-rendering and renumbering what was
  left; **Clear rules** sits beside Add rule and appears only when there is
  something to clear. The picker beside it was `flex: 1` and ran the width of
  the block for an option needing a third of it — measured at 156px sized to its
  longest kind, against a 560px row.
- **Two texts that outlived what they described.** The FROM NAME help ended with
  "tidy them up with **Clean up** on the preview bar" — a button that no longer
  exists, for a step that is no longer separate — and the wand's tooltip in the
  markup still said it pinned the rules to the side panel. Every other hint and
  all 47 tooltips were checked against what is on screen and name something that
  exists.
- **Three places stopped saying Discogs when the source is something else.**
  The empty state under the results read *"Search Discogs to see releases."*
  with MusicBrainz selected two rows above it; the TAGGER tab's tooltip named
  one of the three sources; and a staged import was described as `Import Discogs
  release` whatever it came from — which put the wrong source in the plan bar
  and in the undo journal, where the description is what tells you months later
  what a batch did. The first two are now generic, and the plan names the source
  it actually used. Where the provider *is* the subject — its token field, the
  shipped `Discogs cleanup` preset, the `Discogs Release ID` frame — the name
  stays.
- **The table's placeholder has room again.** Lining that box up with its
  neighbours took its margin away everywhere — right in the rule chain, where it
  stands among full-width controls, wrong in the file table, where it stands
  alone in an area and landed flat against three borders. It keeps its distance
  where it stands alone and takes the rows' width where it stands among them.
  Its corner matches them too: 4px among 6px cards was the one outlier in a
  sweep of every border in the app — 6px for controls, 4px for the two small
  filter toggles, 10px for large surfaces, 999px for the floating plan pill and
  partial radii for the fused halves of the search field, all as intended.
- **The empty-state box lines up with the rows around it.** It carried a margin
  of its own, so the dashed placeholder stood a few pixels narrower than the
  controls above and below it — a misalignment where a stand-in for those very
  controls should match them. Its corners match them now too, instead of being
  the one rounder thing in the column.
- **Empty states lost their diagonal stripes.** The inert motif behind one line
  of text was busier than the sentence in front of it, and heavier again in the
  dark theme; the dashed edge says "placeholder" on its own. The stripes stay
  where the texture earns its keep — the cover well, disabled controls, and the
  skeleton loaders, where the movement is the point.
- **Empty states are a line, not a panel — everywhere.** "Nothing here yet" had
  24px of padding inside a striped box with another 10px of margin around it, in
  the file table, the search results, the deduplicator and the rule chain alike:
  the least valuable sentence on screen, given the most room on it. It gets a
  line's worth now.
- **The folder path takes focus as one control.** Sweeping for the shape behind
  the search-field fix turned up the same arrangement in the top bar: the button
  naming the open folder and the caret beside it are borderless halves of a box
  that carries the border and the fill, so the shared focus ring drew itself
  around whichever half had focus, inside the outline that is already the field.
  The box takes the ring and the accent edge now, and its halves stop drawing
  their own. The filter's two flag toggles and the List/Grid segments were
  checked and left alone: those are separate controls sitting together, not
  halves of one.
- **The focus edge stopped leaking inside the search field.** The Discogs query
  is a composite — an input and the caret that opens recent queries, sharing one
  outline — and it draws focus as a whole. The accent edge added with the softer
  ring belonged to whichever half had focus, so it showed through as a green
  sliver one line inside the ring already marking the field: two indicators for
  one control, one of them a fragment. Both halves take the edge now, so the
  pair reads as the single field it is.
- **The scope select is as wide as what it holds.** `Apply to` stretched to the
  full width of the panel while its longest option is *All tag fields* — 505px
  of control for a 110px value, with the menu it opens sized to its own content
  and so visibly narrower than the thing that opened it. And the focus ring it
  wore is softer: two solid pixels of accent around a control that already has a
  border read as a slab, so the halo is translucent — it keeps its hue over a
  panel, a row or the table, in both themes — while the control's own border
  goes full accent, which is what makes the focus unmistakable.
- **The transform dialog spends its height on the chain.** It opened with two
  headings for one thing — the dialog's, naming the job, and the block's own
  saying less — followed by a general line about previews that the line under it
  already answered precisely. An empty chain then showed a 120px striped panel
  to say *nothing here yet*: the least valuable sentence on screen given the
  most room on it. The second heading and the redundant hint are gone, "no rules
  yet" is one quiet line, centred as it was, and the dialog grows with the chain
  up to 92% of the window — a cap, not a height, so a chain of two rules does not
  come with half a screen of nothing under it. The group shelf can grow to 240px
  inside it, and the shelf of groups has **no cap of its own** in there: a second,
  smaller limit inside the dialog made the list you pick from a four-row
  scrolling window while the dialog had room to spare, so the eight built-in
  groups now stand at full height and the dialog grows to fit them (#244). If it
  ever reaches the window, the body scrolls as one column instead of two nested
  scroll areas. The seams inside it are
  tight — one form read top to bottom does not need the spacing of a page with
  regions to tell apart — and the note about when the chain runs is a line of
  text rather than a tinted box.
- **The chain-level scope row is gone.** With the target on every rule it had
  one job left — setting what the next rule starts on — which is a labelled row
  for a default you can change in the rule's own row a second later. A new rule
  inherits from the rule above it instead, so a run of steps over one field
  still costs one choice. Loading a saved group now writes its group-level
  target onto each of its rules, since there is nowhere else to keep it, and a
  scope this build doesn't list stays on the rule rather than being silently
  re-aimed at every tag.
- **Each rule aims at its own field.** The scope was a property of the whole
  chain, so one chain had one target and "upper-case the catalogue number, lower
  the titles" meant two chains — with the second one a saved group to remember
  to run by hand. The target now belongs to the rule: every rule row picks one,
  and the row above the chain is what a new rule starts on. Consecutive rules
  that agree run as one chain, so a chain whose rules all name the same thing is
  exactly what it was before, order preserved either way. Saved groups can hold
  it too — the scope on a rule is optional and absent means "whatever the group
  says", which is every group written until now. And the picker offers **every
  modeled field** rather than ten of them: Catalogue #, BPM, Composer,
  Publisher, ISRC, URL, Year, Track and the rest were always understood by the
  runner, just never listed.
- **A rule chain per job, and it runs as part of the job.** One chain shared by
  everything was wrong in a way that only shows in use: RENAMER wants a space
  turned into an underscore and FROM NAME wants exactly the opposite, so
  whichever was set last quietly ruined the other. Four jobs now have a chain of
  their own — importing a release, reading tags out of a name, renaming, and the
  general-purpose one in GENERATOR — and each persists, so it is set up once.
  **EDITOR has none on purpose**: a value typed by hand must come out as typed,
  alternating capitals and all, and the wand is not offered there or in the
  modes that produce no values. The saved groups stay global, because a shelf
  you load from should not depend on where you stand.
- **One press instead of two.** Getting cleaned-up tags out of a file name meant
  pressing **Preview tags** and then remembering to press **Clean up staged** —
  and forgetting the second gave you the raw values with no error to say so. The
  context's own action now runs its own chain over the plan it just built: the
  tags then FROM NAME's rules, the new names then RENAMER's, the provider's
  values then ONLINE's *before* they reach the edit buffer — which is where the
  shipped **Discogs cleanup** group was always meant to be used. One press, one
  Apply, one undo entry; an empty chain changes nothing. The docked block lost
  its run button and the plan bar lost **Clean up**, both of which existed only
  for the second press. A plan staged from somewhere with no chain of its own —
  a hand edit, a cover change — is still cleaned in GENERATOR, whose button
  retargets to a staged plan when there is one. A failing chain gives back the
  plan it was handed rather than nothing.
- **The rule groups are a list in the block, not a popover over a popover.**
  Every row carried three controls doing similar things — a tick, a name that
  toggled the tick, and a **Load** link. Clicking the name now loads the group
  into the chain, the link is gone, and the ticks stay for what they are for:
  composing several groups into one plan with **Run N ticked**. Saving and
  deleting are where they were.
- **The staged-plan bar stays inside the window, and stops reciting the mask.**
  The pill is centred on the table and was as wide as its contents demanded, so
  in a narrow window half of it hung off the left edge with no way to bring it
  back. It is now capped to the table's width, and what gives way is the plan
  description — the count, the Show-old toggle and the three gate buttons keep
  their full size at any width. The description itself was the whole pattern:
  `Tags from name: %albumartist%_-_%album%_(%catalognumber%)…`, the longest
  thing on screen saying the least, a few centimetres under the field where that
  pattern had just been typed. The bar now names the operation — *Tags from
  name*, *Rename by mask* — with the full text on hover. The undo journal still
  records the whole description, which is where the mask is what tells you
  months later what a batch did.
- **The group list stopped collapsing into an unlabelled grey strip.** In a
  flex column an item that scrolls may shrink below its content, and short of
  room this one did — down to ten pixels of padding with its rows still inside,
  showing as a grey bar with nothing on it. It keeps its height now and the
  block around it scrolls.
- **The tooltip wraps instead of eating its own text.** It went out as one line
  with an ellipsis and a 260px cap, so every title longer than that was cut in
  half — "Transform the selected files' tags — the GENER…". On a control whose
  only label is its glyph the tooltip is the whole explanation, and the half
  that went was the half saying what the button does. Up to 280px and as many
  lines as the sentence needs; nothing sits below a tooltip to be pushed out of
  place.
- **The Play button in the status bar is flat like the rest of the player.** It
  is the player's own toggle while the row is down, but it sits outside the
  player element, so the rule that flattened the transport buttons never reached
  it: a bordered, filled, rounded box on a bar of flat glyphs and small text.
  Same size, same glyph, same hover fill as the transport now.
- **The hairline under the player's track title is gone.** It was never a border
  or a divider: the shared button style ends with a small drop shadow, and every
  rule that flattens a button stripped the border and the fill but not the
  shadow — on a transparent, borderless box the only thing left for it to paint
  is a 1px smudge along the bottom edge. The title box spans the whole row,
  which is why it read as a line drawn from the title to just short of the time.
  Sweeping the live interface for the same combination found 25 of them: the
  folder path controls in the top bar, every padlock in the editor, and every
  entry of both context menus. All reset, the way the icon buttons and the small
  text buttons already were.

## [0.11.1] - 2026-08-20

### Fixed

- **The Windows build works again.** Asking for the trash crate without its
  default features — done to drop a timestamp reader nothing here uses — also
  dropped the COM apartment mode, which is not optional: on Windows that crate
  refuses to compile unless one is named. Nothing showed on macOS or Linux,
  where the module is not built, and CI builds only Linux, so the first sign of
  it was the 0.11.0 release build failing on both Windows targets. The apartment
  mode is now asked for by name.
- **CI compiles for Windows now.** The break above was a dependency wrong for
  one platform only, and nothing looked at that platform until a tag was pushed
  — which is after a release is published. A second job runs clippy and the
  tests on a Windows runner on every push. Not a bundle build: the release
  workflow packages the installers, this only has to prove the code compiles.
- **Four tests no longer assume a POSIX path separator.** The first Windows run
  found them: three built an expected path as one `join` of `"folder/name.flac"`,
  where the `/` stays literal on Windows while the code under test joins
  components and produces `\`, and one took a file name off a path by splitting
  on `/`. The expectations were wrong, not the behaviour — the pattern that has
  to accept either separator passed. Test-only; nothing shipped changes.

## [0.11.0] - 2026-08-20

### Added

- **The seek bar draws the track's waveform.** The plain slider is now a
  loudness envelope, with the played part in the accent colour, a playhead, and
  the same click-and-drag seeking it always had — the range input is still the
  control underneath, so the keyboard and every existing behaviour are
  unchanged. The envelope is **RMS, not peak**: the loudest sample per bucket
  draws a solid block for anything mastered in the last thirty years (measured
  on a real track it sat at 216 of 255 with most buckets at the ceiling), while
  RMS follows how loud a passage actually is, so an intro, a breakdown and a
  drop are three different heights. Decoded through the same path playback uses,
  so anything the player can play is something the bar can draw, and cached per
  file and modification time so replaying a track costs nothing. A track being
  decoded shows a centre line and still seeks; a file that will not decode keeps
  it, silently.
- **A button to re-read the open folder.** Files change under the app — one is
  dropped into the folder, a track is edited elsewhere — and the only way to see
  that was to go back through the folder chooser. The button beside Browse…
  re-scans and re-reads tags while keeping everything a reopen would throw away:
  sort, grouping, filter, columns, the mode you are in, the selection and any
  pending edits, all of which survive for files that are still there and are
  dropped for files that are not. It reports what moved ("3 tracks, 1 more"),
  and it is inert while a change is staged — discarding a plan is a decision,
  not a side effect of refreshing.
- **A right-click menu on the file column**, with two entries. **Remove from the
  list** takes files out of the table without touching disk, for narrowing a
  working set by hand; a re-read brings them back. **Move to Trash…** puts them
  in the system Trash after a confirmation that names how many. The menu acts on
  the whole selection when the row you clicked is part of it, and otherwise on
  that one row — which it selects first, so what is about to happen is visible
  before it happens. A deletion is confined to the open folder the way every
  write already is, refuses the whole batch if any path fails that check, and is
  deliberately not in the undo history: the journal cannot bring a file back out
  of the Trash, which is exactly why this is the Trash and not a delete.
- **Fields can be locked against change.** A padlock beside every field in the
  EDITOR panel marks it as not-to-be-touched: no import, transform, rename,
  clear-tags or hand edit can change a locked field, its column in the table
  carries a padlock in the header and its cells no longer open for editing. The
  lock is enforced where plans are built, not where they are applied — a locked
  field never enters a change in the first place, so the diff you approve is
  the diff that runs. What a lock kept out is reported rather than silently
  dropped: the Apply bar names the fields and how many files each would have
  touched, and an operation a lock leaves with nothing to do says so instead of
  reading as "nothing to change". Locks last for the session and are
  deliberately not persisted — one set months ago and long forgotten would make
  every operation quietly do less than it says. The Track/Disc numbers lock as
  one, since a renumbering rewrites them together.

### Changed

- **The README describes masks as they now are.** Its RENAMER paragraph still
  presented a mask as placeholders, `[...]` sections and zero-padding — the
  grammar before the function language landed. It now says what a mask actually
  is: `$name(arg,arg)` calls around the placeholders, arguments that are
  patterns themselves and therefore nest, forty-one functions across the three
  groups, the empty-is-false rule the language shares with `[...]`, and why a
  mask that calls a function only renders. Discoverability for someone reading
  the repo; the in-app reference already listed every function.

- **Dependencies are compiled optimised in debug builds too.** Only
  dependencies — our own crates stay unoptimised and quick to rebuild. Audio
  decoding is why: a waveform for a six-minute track took 26 seconds through an
  unoptimised decoder against half a second through an optimised one, and the
  debug bundle is what gets run all day. The cost is one slower first build,
  since dependencies are compiled once.


### Fixed

- **The file count no longer wraps to make room for the player.** In a narrow
  window "3799 files · 3 selected" broke across two lines and took the whole bar
  taller with it. The label is a short fixed phrase and now neither shrinks nor
  wraps; the player gives way instead, which its waveform can afford — it just
  shows less detail.
- **One bar at the bottom instead of two.** The status bar and the player were
  two strips stacked on each other — about 90px of chrome for what reads as one
  — with the whole middle of the status bar empty. The player now sits in that
  middle: the file count on the left, the player between, Preview edits on the
  right, and the bar shrinks back when nothing is playing.
- **Clicking the player's title finds that track in the table.** It selects the
  track alone, makes it the keyboard anchor and scrolls it into view — after a
  few minutes of listening, with a filter on or the table scrolled elsewhere,
  "which row is this?" is a real question and the bar is the only thing that
  knows. A file no longer in the open library says so.
- **The player row gives its width to the waveform.** The elapsed/total time
  moved onto the title's line, at the right end of it — the two answer the same
  question, and the time no longer needs a column beside the bar. Volume folded
  away behind its own button: a slider used for a few seconds at a time was
  holding a fixed strip of the row permanently, and the button still shows the
  state, so muted is readable without opening anything. Clicking it opens a
  popover with the mute toggle beside the slider. Between them the waveform
  gained a few hundred pixels.
- **The unplayed half of the waveform can be seen.** It was drawn in the border
  colour — a hairline colour by definition, wrong for half the picture — and is
  now the muted text colour at half opacity, legible in both themes without
  competing with the played part.
- **The played colour no longer lags the playhead.** A bar was painted as played
  only once all of it was behind the cursor, so the bar under the cursor stayed
  grey and the colour appeared to trail it. A bar counts as played once the
  playhead has entered it.
- **A thinner volume slider**, and **the player row no longer selects as text** —
  dragging the seek bar used to highlight the title and the clock along the way.
  (Fixed twice: the first attempt carried only the unprefixed `user-select`,
  which a Chromium check passes and the app's own webview does not.)
- **The player's transport buttons are flat, and the track title is readable.**
  The five glyphs wore the shared button chrome — a border, a fill and a shadow
  each, and not even the same width, since the repeat button carries a
  superscript — so a row of transport controls read as a row of boxes. They are
  glyph-only equal squares now, with a fill only under the pointer. The title
  moved from a fixed column beside the seek bar, where most titles were
  ellipsised after a few words, to its own line above the waveform, where it has
  the whole width; the seek bar's length no longer depends on it either, which
  is what the fixed column was for. Disabled transport buttons dim again — the
  waveform change had rewritten the selector that did it.
- **The field padlocks no longer come and go with the mouse.** They were
  revealed on row hover, and WebKit holds a stale hover state on rows the
  pointer has merely passed over — so a random handful stayed on screen and the
  rest did not. They are always visible now: a faint outline beside every field,
  accent-coloured once the field is locked.
- **Locking a column no longer makes the table header a line taller.** The
  padlock in the header wrapped onto a line of its own — the shared icon glyph
  is a block element, and the header label does not wrap — so the whole header
  row grew the moment any field was locked. It now sits beside the column name
  and the header keeps its height.

- **A cell being edited offers the values the library already holds.** Typing an
  album artist that eleven other files already carry is how a single letter of
  drift gets in — "Various" beside "various", "Warp Records" beside "Warp" — so
  a double-clicked cell now lists what the open files say for that column, with
  the count of how many carry each value beside it, most-used first. What starts
  with the typed text comes before what merely contains it, and the matching
  part is marked. A value staged but not yet applied counts too: correcting one
  row and reaching for the same wording on the next is the case this is for.
  **It never types for you** — nothing is inserted until a row is chosen, no row
  is highlighted by default, and Enter reaches the list only after ↓ or ↑ has
  stepped into it, so "type it and press Enter" is exactly the gesture it always
  was. ↓ on an untouched cell opens the whole list, Esc dismisses it, and a
  click picks a row. Silent on the columns where a repeat means nothing — title,
  ISRC, URL, track/disc numbers and BPM.

- **Masks can do arithmetic.** The third and last group of the mask function
  library: `$add` `$sub` `$mul` `$div` `$mod` `$min` `$max` `$round`, listed
  under **Math** in the reference popover. Numbers are decimal, because the one
  field anybody really computes with is BPM and it is routinely `128.5` —
  `$div(%bpm%,2)` on a 128.5 track gives `64.25`, not a truncated `64`, and a
  result never comes out as `64.00000001`: six decimals, trailing zeros
  removed. Two decisions hold across the whole group. An operand that does not
  read as a number counts as **0**, so `$add(%bpm%,1)` on a file with no tempo
  is a `1` rather than a rename of a thousand files stopped by one of them; the
  places argument of `$round` is written in the pattern, so a bad one still
  reports itself. Division by zero produces **nothing** — the language's own
  empty value, which a `[…]` section drops around and `$if2` can replace. Note
  that `0` is a value, so a section wrapped around a computed value always
  survives: `[' ('$if(%bpm%,$div(%bpm%,2))')']` is how a pattern says "only when
  there is a tempo".

## [0.10.0] - 2026-08-18

### Added

- **An import can bring the release's cover with it.** Until now importing tags
  from a release wrote the text fields and nothing else; getting the artwork on
  took a second button, a second Apply and — the part that actually bit — a
  second entry in the journal, so undoing "the import" gave back the tags and
  left the cover behind. Now they are one change: one Apply writes both, one
  undo takes back both. **Settings › Online import › Cover art** has three
  states, and the default is **If missing** — a file carrying no artwork gets
  the release cover, a file that already has one is left exactly as it is,
  decided per file so a mixed selection is filled in precisely where it is
  needed. **Always** replaces existing artwork; **Never** is the old behaviour.
  Because the table has no column for artwork and a cover change would otherwise
  make a row go quietly staged, the action bar and the toast now name it —
  "Edit tags + cover on 3 files". (#207)

### Fixed

- **Undo now brings a destroyed ID3v2 block back frame for frame.** Removing or
  converting a block used to put it back by rebuilding it from what the app can
  read — its fields and its pictures — so anything the app has no field for was
  gone for good: DJ cue points, ratings, player-specific frames. The app warned
  about it, but a warning is not an undo, and the reachable case was real —
  converting away from ID3v2 destroys the block that holds exactly that data.
  The block is now kept as bytes before it is destroyed, and undo writes those
  bytes back, so what comes out is what went in. ID3v2 only, which is where that
  data lives on the containers people tag; every other kind still rebuilds, and
  still says so before you commit to it. The conversion dialog now tells the two
  apart instead of always assuming the worse one. (#206)

## [0.9.0] - 2026-08-18

### Added

- **A file says which tag blocks it carries.** A new **Tag types** column, and a
  line in the tag editor when there is something to say — `Reading ID3v2 — this
  file also carries ID3v1`. One file can hold several answers to the same
  question, and until now nothing showed you that: the values you saw came from
  one block while other software read another, which is exactly the confusion
  behind #194. The block being read is named first, and it is also the one a
  write goes to. Free — it comes off the probe the listing already does. (#47)

- **And now you can take one of those blocks off.** Beside that line in the tag
  editor there is a **Remove ID3v1** — or APE, or whichever spare block the
  selection carries — and it strips exactly that one, leaving the block the
  values come from, and every other block, untouched. This is the answer to a
  file that shows one artist here and a different one elsewhere: the stale
  second answer goes, the good one stays. It is an ordinary staged change, so
  the diff bar and undo work on it like anything else, and undo puts the block
  back with what it held. Only the spare blocks are offered — emptying the one
  being read is what **Clear tags** is for. One caveat, and the app says it
  before it stages anything: undo rebuilds a block from its text and pictures
  rather than from its bytes, so for anything but ID3v1 a frame the app has no
  field for — a cue point, a rating — would not come back. ID3v1 holds seven
  text fields and nothing else, which is why that one is exact. (#47)

- **Tags can be written as a different kind of tag block.** **Convert…** beside
  the block line in the tag editor: pick what to write these tags as — ID3v2,
  APE, Vorbis Comments, ID3v1, whichever the file's container can carry — and
  the app writes that block from what the current one holds and drops the old
  one, so the file is never left carrying two answers to the same question. Only
  targets *every* selected file can take are offered, and a selection reading
  from two different blocks is not offered the conversion at all, because there
  would be no single source to convert. Undoable like anything else. The one
  case worth naming: **switching an ID3v2 block between 2.3 and 2.4**, which
  restamps the header and keeps every frame — cue points included — rather than
  rebuilding the block, so it is lossless in both directions and undo puts the
  original revision back. Every other conversion rebuilds the block from the
  values the app can read, and says so first: the dialog names the fields the
  target has no room for (worked out by putting the values through the real
  conversion, not from a table) and warns that anything the app cannot read
  would not come across. (#205)

- **A mask can ask a question, not just reshape an answer.** Eleven more
  functions: `$if`, `$if2`, `$equal`, `$nequal`, `$and`, `$or`, `$not`,
  `$greater`, `$longer`, `$isnumber` and `$in`, listed under **Logic** in the
  reference behind every mask box. The one worth reaching for first is
  `$if2(%albumartist%,%artist%)` — the album artist, or the artist when there
  isn't one — which no pattern could express before: an optional `[…]` section
  can drop a part but cannot put another one in its place. There is one rule for
  what counts as true, and it is the rule `[…]` already followed: **a value is
  true when it is not empty**. Inside these functions a missing tag is simply
  empty rather than an error, because asking whether something is there cannot
  fail on the answer being no. `$greater` compares as numbers rather than as
  text, so `9` is not greater than `10`. (#202)

### Fixed

- **Two kinds of awkward file are no longer given up on.** A file that failed to
  read was listed as unreadable and left alone, which was the safe thing to do
  but not always the right one. Reading now tries harder before it gives up: the
  same parse as before, then the backend's other parsing mode — the two forgive
  *different* faults, and a file whose only problem is a malformed identifier
  frame is read by the second — and finally the container the file's extension
  names, for a file whose audio starts far enough behind padding that the format
  is guessed wrong entirely. Found on a real 3799-file library where exactly two
  files were affected: one lost nothing but its own tags, the other was hiding a
  title, a musical key and a tempo. Costs nothing for a file that reads first
  time, which is very nearly all of them. (#204)

## [0.8.0] - 2026-08-17

### Added

- **A mask can call functions.** `$upper(%artist%)`, `$left(%title%,20)`,
  `$swapprefix(%albumartist%)` — twenty-two of them, covering case, slicing,
  trimming, padding, search and replace, and three that know something about
  music: `$stripprefix` and `$swapprefix` handle a leading *The*, and `$cutmix`
  drops a trailing *(Original Mix)* or *(Remastered)* while leaving a remixer
  credit alone, because that one names a different recording. Arguments are
  patterns themselves, so calls nest and a placeholder or an optional `[…]`
  section can sit inside one. The full list is in the reference behind every
  mask box, under **Functions**; clicking one drops an empty call in with the
  cursor already between the brackets. Two things worth knowing: a pattern that
  calls a function can build a name but can no longer *read* tags out of one —
  a transformation cannot be run backwards — and a `$` that doesn't begin a call
  is still just a dollar sign, so patterns written before this keep working.
  (#73)

## [0.7.0] - 2026-08-17

### Changed

- **The tag backend is three releases newer.** Moving from 0.22 to 0.25 brings
  three releases of parsing fixes and format support, and takes away the one
  thing the custom fields were built on: the backend's generic tag no longer has
  any way to hold an item it doesn't recognise. Those items — everything you add
  by hand, plus the ReplayGain values and release ids a real file carries — are
  now read from and written to the format's own tag directly: a `TXXX` frame on
  MP3, AAC, AIFF and WAV, a comment on FLAC and Ogg, a freeform atom on M4A, an
  item on the APE formats. Verified on real files of every one of those: an
  edit, a clear and an undo leave DJ cue points, artwork, ReplayGain, the legacy
  ID3v1 block and everything another tagger wrote exactly where they were. The
  minimum Rust version rises to 1.89 with it. (#201)

### Fixed

- **A custom field keeps the name the file spells it with.** A field the backend
  recognises but the app has no column for — the ReplayGain values, the
  MusicBrainz ids — was listed under an internal name and, worse, written back
  under that name: a `REPLAYGAIN_TRACK_GAIN` read as `ReplayGainTrackGain` and
  the next save put the value in a frame of that name, where nothing else looks
  for it. The name now comes from the file, both ways. (#201)

- **What encoded a file is left alone rather than edited or cleared.** The
  encoder and its settings, the length in milliseconds and the file-type frame
  read back as ordinary editable fields, so they filled rows in the tag editor
  that mean nothing to change — and a clear wiped them along with the metadata.
  They describe how the file was made, not what is on it, so they now sit with
  the encoder header and the DJ cue points: never shown, never written over,
  never claimed as cleared. (#197)

## [0.6.1] - 2026-08-17

### Fixed

- **Clearing the tags on an MP3 no longer leaves a stale ID3v1 tag behind.**
  Clearing looked like it did nothing: the values came back, cut off at thirty
  characters. That is an ID3v1 field — the file carried a legacy tag beside its
  ID3v2 one, only the ID3v2 one was ever written, and once it was cleared the old
  ID3v1 was all that was left to read. The same silence covered ordinary edits:
  the app showed the new value while anything reading ID3v1, older DJ hardware
  included, still read the old one. A file that has one now gets it written with
  everything else, and loses it when there is nothing left to put in it; a file
  without one never acquires one. Cover art and DJ cue points are untouched —
  ID3v1 can hold neither. (#194)

- **A toast no longer covers the staged-change bar.** The message announcing a
  staged change landed on the Discard and Apply buttons it was about; it now sits
  above the bar while one is floating over the table. (#195)

- **Folders keep an order you can predict, and an apply keeps the sort.** With a
  column sort active, folder headers came out in the order of each folder's
  first file — which reads as random — and applying anything re-read the library
  into scan order while the header still showed a sort, so everything jumped and
  the folder being worked on appeared to move. Folders now take their own order
  under a sort, in its direction, and keep the scan order when nothing is
  sorted; an apply or an undo re-sorts what it re-read. (#196)

- **Lining up files with a release no longer moves every folder in the
  library.** Matching against a release, or dragging one row to a new place,
  ended by switching the column sort off — and the sort is what held the folders
  in place, so ordering three files sent every folder somewhere else, and the
  next apply moved them again. Both now keep the sort and say what they did: the
  sorted column's arrow fades to mean "some files were placed by hand", and the
  next sort, apply or undo puts everything back under the header's rule. (#198)

- **Auto-match and Match by length alternate.** The button offering the second
  rule never offered the first one back, so a length match that crossed the
  wrong two files could only be undone by changing the selection. Each press now
  runs its rule and offers the other one. (#199)

- **The search box's focus ring goes round the whole box.** The field and the
  caret beside it are one control, but the ring was drawn round the field alone:
  square where the two meet, spilling over the caret's edge, with the caret's
  grey border carrying on outside it. It now follows the control's own contour,
  from either side. (#200)

## [0.6.0] - 2026-08-17

### Added

- **A release card says how far each track's length is from your file's.** An
  expanded tracklist now reads `8:04 · +2s`, coloured by how far off it is:
  within a couple of seconds is the same recording, up to ten a different master
  or fade, beyond that something else. Each track takes the selected file
  closest to it in length — one file to one track, closest pairs first — rather
  than the position the import would use, so three files of a five-track release
  still line up with the three tracks they really are. A tally in the tracklist
  header ("3 of 5 lengths match") answers the question the rows imply, and both
  follow the selection as it changes. That is enough to tell a rip of one
  edition filed under another's catalogue number apart before anything is
  written. (#188)

- **The last eight folders you opened are one click away.** A caret at the right
  of the library indicator drops the list; picking one opens it. Each row reads
  like the indicator — folder name, parent dimmed in front, whole path in the
  tooltip — most recent first, and reopening a folder moves it up rather than
  adding a second row. A folder that has since moved or been unmounted leaves
  the list when opening it fails, with a word saying so. Loose files dropped on
  the window aren't a folder anyone chose, so they aren't remembered. (#180)

### Changed

- **The top bar names the open folder instead of half-showing its path.** The
  text box that answered "which library is open?" with
  `/Users/me/Music/Temp mus…` is now an indicator: the folder in full, the
  folder above it dimmed in front, the whole path in the tooltip. Click it and
  it becomes the field again, with the path selected so a pasted one replaces
  it; Escape leaves without changing anything.

  Browse… and Open are one button. It offers **Browse…** until the field says
  something other than what is open, and **Open** from then on — decided by that
  difference rather than by focus, so reaching for the button after pasting a
  path doesn't turn it back into Browse just in time to open a folder dialog
  instead. (#177)

### Added

- **A second press on Auto-match orders by length instead of by name.** The
  button matches on names as before and then offers **Match by length**, which
  reorders the selected files to the durations the release lists and ignores
  what they are called. It pairs one file to one track, closest pairs first, and
  it may cross — which is the case names cannot express: two tracks whose names
  are swapped against their lengths, each matching its namesake exactly while
  the running times say otherwise. It claims nothing more than ten seconds out,
  and where two tracks run within a couple of seconds of each other it says the
  order can't be told apart rather than guessing. The offer resets when the
  selection or the search results change; pressing again re-runs the length
  match rather than going back to names. (#191)

### Changed

- **The queries a selection can build hang off the search field itself.** The
  dropdown that named where a query could come from — Manual, Folder name, File
  name, Album, Artist + Title — is gone; a caret at the end of the field opens
  the same sources showing the **text** each would search for, with its name as
  a hint. So you pick a query rather than a mode, and see what it is before
  committing to it. A source with nothing to offer doesn't appear, two sources
  producing the same text are one row wearing both labels, and with nothing
  selected the menu says so. Typing no longer resets a label that was only ever
  a claim about the box. Same shape as the library indicator and its recent
  folders, one control instead of two, and a wider field in a narrow panel.
  (#193)

- **The file table builds only the rows the window shows.** It used to keep one
  DOM row per file, so a library of a few thousand paid for rows nobody could
  see — and every operation was priced against the library rather than against
  the window. What the table shows is now a model, of which only the visible
  slice exists as rows, held in place by spacers so the scrollbar still means
  what it says. Selection, select-all, Shift-ranges, folder selection, keyboard
  navigation and the player's running order read that model, so a file the
  window doesn't hold is still in scope for everything it was in scope for
  before, and fitting a column to its content still measures the whole list —
  the widest values are lent to the table for the measurement. Measured on a
  library of 3799 files, with the DOM down from 4117 rows to about 46: opening
  it 2874 ms → 566 ms, sorting a column 5149 ms → 79 ms, expanding every folder
  2684 ms → 24 ms, deselecting everything 582 ms → 8 ms, a keystroke in the
  filter 56 ms → 2 ms, leaving a staged change 220 ms → 83 ms. (#189)

### Fixed

- **A match by name no longer sounds sure when the lengths disagree.** Auto-match
  decides on titles and never looked at how long anything runs, so a folder
  whose names line up perfectly against running times that say otherwise was
  reported as a clean match. It now weighs the result against the lengths and
  says so: how many disagree and by how much, in the warning colour rather than
  the ordinary one. When a different assignment of the same files would fit the
  lengths markedly better — the crossed case — it points at the second press
  that would do it. Ordinary rounding and fades stay quiet: it takes more than
  ten seconds to be worth a word. (#192)

- **The seek bar seeks.** Dragging it moved the time and the thumb while the
  audio carried on where it was — on FLAC, ALAC, AIFF and WAV; MP3 was fine.
  The audio backend decoded those formats through a decoder with no seek support
  at all, and the player moved its clock without looking at whether the seek had
  been accepted, so the readout told a story nothing was playing. Every format
  now decodes through Symphonia, which knows how to seek, and the clock only
  moves when the audio did — if a decoder ever refuses, the bar goes back to
  where the sound really is and says so instead of pretending. Verified by
  seeking to three seconds before the end of a real file in each format and
  watching playback actually end. (#190)

- **Staging a change no longer rebuilds every row of the library.** Bringing a
  release into three files of a few thousand rebuilt all of them so that three
  could show a diff, and undoing that on discard cost the same again. Only the
  rows a plan touches differ now; the rest recede by a rule that costs nothing
  per row, so the table is patched where it changes instead of thrown away.
  Measured on a library of 3799 files: staging three changes went from 4.3 s to
  0.26 s, leaving the staged state from 159 ms to 11 ms. A staged file the
  filter would hide still needs the full renderer, and still gets it. (#186)

- Staging an import no longer repaints the file table twice. Bringing a release
  into three files of a few thousand rendered every row, then rendered every row
  again to show the diff — the first one only to throw it away. The same applied
  to the field editor's Apply. The remaining cost, repainting untouched rows to
  stage a handful, is #186. (#186)

- The toast after opening a library counted in the plural whatever the number.
  (#187)

- **Auto-match no longer throws its answer away when the folder holds fewer
  files than the release has tracks.** Three files of a five-track EP matched
  correctly and were then silently demoted to filler, because a match to track 4
  or 5 had nowhere to go while all five tracks were still ticked — the import
  pairs the i-th enabled track with the i-th file. What reached the import was
  the original order against tracks 1–3, which would have tagged *Affairs Of The
  Heart* as *Delicious (Radio Edit)*.

  Matching now sets the ticks to agree with itself: exactly the matched tracks
  stay enabled, the files line up in their order, and the toast says how many of
  the release's tracks were left out. (#185)

- **A large library stops making every click expensive.** With a few thousand
  files open, selecting a row took a quarter of a second, select-all took a
  second, and the filter lagged a word behind the typing — the tag-field grid
  looked each selected file up by scanning the whole library, once per file and
  again per field, while the table repainted in full for anything at all.

  Files are indexed by path now, only the rows whose selection actually changed
  are repainted, and the filter renders once you pause instead of once per
  character. Measured on 3799 files: a row click **238 ms → 12 ms**, select-all
  **1063 ms → 93 ms**, and six keystrokes in the filter **~900 ms → 1 ms** of
  blocked typing. (#184)

- **One bad year no longer hides a whole file.** A handful of tracks in a large
  library listed as *"couldn't read tags — file left untouched"*, with nothing
  else about them visible. They were not damaged: each carried a malformed year,
  and the tag backend's default strictness rejects the entire file over that one
  frame. Which is the wrong way round — a file with a broken year is exactly
  what someone opens a tagger to fix, and every player reads it fine.

  Files are read leniently now: a frame that cannot be parsed is skipped and the
  rest of the tag comes through, so title, artist, key and tempo are there to
  see. The unreadable frame is absent rather than guessed at, and saving the
  file rewrites its text frames from what you see — which repairs it. (#183)

- **A path pasted from the file manager opens the folder now, and says so when
  it can't.** Finder wraps a path containing spaces in single quotes, so pasting
  one opened nothing and left an empty table that looked exactly like a folder
  with no music in it. A pasted path is cleaned up first — surrounding quotes of
  either kind, stray whitespace, and the backslash-escaped spaces a path dragged
  into a terminal carries — and the cleaned path is what the field then shows.
  Opening something that is not a folder is now an error with a message instead
  of an empty listing. (#179)

- Clicking the library indicator opened the path field *beside* it instead of in
  its place, so both shared the row and each was cut in half, and the bar shifted
  while the field was focused. The field now takes the indicator's place in a
  slot that keeps its size, so nothing moves. (#178, #181)

- A folder name too long for the bar ran under the recent-folders caret. The
  name now gets the whole width it needs: when the line won't fit, the parent
  path is dropped rather than shaved, so the bar reads either
  `…/Temp music/**folder**` or the folder name alone — never two ellipses and
  half a parent. The full path stays in the tooltip. (#182)

- The release badge quietens its track count. The catalogue number keeps the
  bundled monospace — it is an identifier, the slashed zero tells `0` from `8`,
  and the tabular digits line the chips up down a list of results — and the
  count beside it now sits a weight lighter, so the badge stops competing with
  the release title. Both halves stay in one face: a second one at the same size
  sits at a different x-height and pulls the pill apart. (#175, #176)

## [0.5.3] - 2026-08-16

### Added

- **A reorganize carries the rest of the folder with it.** Filing an album out
  of an unsorted folder used to take the tracks and their sidecars and strand
  everything else — the rip log, loose artwork under a name no sidecar rule
  matches, a `Scans/` subfolder — in a folder that could then never be tidied
  away, because it was never empty. Those files now travel to the same
  destination, subfolders included, and the emptied folder is pruned.

  Deliberately narrow, since this moves files you did not select: it happens
  only when **every** track under the folder is leaving in the same operation,
  and only when they all land in the **same** destination folder. A folder
  holding another album's music, or tracks fanning out to several destinations,
  is left exactly as it was. The preview says how many extra files it will take,
  undo puts all of them back, and Settings › Files › **Carry folder leftovers**
  turns it off. (#161)

## [0.5.2] - 2026-08-16

### Added

- **A Length column.** How long a track runs is the one thing about it the table
  could not show, and it is what separates an edit from an original or a
  truncated rip from a good one. Tick **Length** in Columns ▾: it reads `m:ss`,
  sorts on the actual seconds rather than on the text (so 9:59 comes before
  10:01), filters like any other column, and is read-only — a playing time is a
  property of the audio, not a tag. It costs nothing to open a library with it:
  the value comes from the same read that already collects the tags. (#172)

- **The Columns menu keeps its actions in view.** Add column…, Fit to content,
  Autofit and Reset to default sit under the column list, and with a dozen
  columns picked the list scrolled past them — nothing on screen said they were
  there. That block now stays pinned to the bottom of the popover while the list
  scrolls behind it, which also makes it obvious that the list *is* scrolling.
  (#174)

- Length is one of the columns a table starts with, next to artist, title, album
  and year. A set you have already arranged is remembered and still wins, so
  this only shows up on a fresh library or after Reset to default. (#173)

- **Drag a column header sideways to reorder the columns.** Until now that meant
  opening Columns ▾ and dragging the grips there; the direct gesture works in
  the table itself, with an accent rule showing which edge the column will land
  against. File stays first and is neither dragged nor dropped onto. The two
  header gestures it shares space with are untouched: a click still sorts, the
  right-edge grip still resizes, and a header that was dragged does not also
  sort. (#89)

### Fixed

- **Searching a metadata source no longer needs a folder open.** Looking a
  release up is something you do *before* choosing files, but the search, the
  release fetch and the cover fetch all went through the open library and
  refused with "no library open" until a folder had been picked. They now run on
  their own. Saving the images next to your tracks still needs a library, for
  the obvious reason. The request spacing is now one cadence per source for the
  whole session rather than being reset every time a folder is opened, so
  reopening one can no longer burst past a provider's rate limit. (#166)

## [0.5.1] - 2026-08-15

### Fixed

- **A file no longer states the same thing twice in two spellings.** Some
  taggers write the label, the release country and the media type into user-text
  fields of their own (`Label`, `COUNTRY`, `OriginalMediaType`) rather than the
  standard places TagRex uses (`TPUB`, `RELEASECOUNTRY`, `TMED`). Those were
  carried over as unrelated custom fields, so after an online import a file
  claimed two labels and two media types with different values, and the editor
  showed both. They are now recognized as the field they mean: the standard one
  wins where a file has both, a lone old-style value carries into it, and saving
  the file drops the leftover. Notation-dependent fields are deliberately left
  alone — a DJ tool's `KEY` may be Camelot where the standard frame is musical,
  so folding those would silently discard one of the two. Any other custom field
  round-trips exactly as before. (#171)

## [0.5.0] - 2026-08-15

### Added

- **Beatport as a third metadata source.** On digital electronic releases the
  general-purpose databases are thin: the mix name is often missing, sub-genres
  are coarse, and label-only digital catalogue was frequently never entered at
  all. TAGGER › ONLINE › Source now offers Beatport alongside Discogs and
  MusicBrainz, with the same search, release cards, cover browser and import.
  It carries what the others cannot: the mix name (kept in the track title, as
  the store spells it), the tempo, the musical key — normalized to the compact
  spelling, so the existing key-notation transform converts it to Camelot — the
  sub-genre, the label and catalogue number, and 1400px artwork.

  Beatport issues API credentials to partners only, so signing in uses the
  public client from its own documentation page, under **your** account:
  Settings › Beatport › Sign in opens Beatport's login page in a separate
  window, and TagRex only ever sees the authorization code that comes back —
  never a password. The access token is renewed automatically and stored with
  the app's configuration, never in the repository. Unofficial access can stop
  working without notice, which is why the source lives in its own crate: if it
  breaks, nothing else does. (#162)

- Tempo and key are now part of a release the app fetches, so an online import
  can write them. Both are per track and silent when the source doesn't state
  them, and both are individually switchable in Settings › Import fields.
  (#162)

### Fixed

- A release with one track read **"1 tracks"** on its card, and a search with
  one hit read "Found 1 entries". Both now agree with the number. Easy to meet
  on a store's catalogue, where single-track releases are the norm. (#167)

- The rest of the counted messages stopped hedging with `(s)`: previews, toasts
  and the count next to each panel's title now read "1 file" or "3 files",
  "1 track" or "12 tracks", across the cover well, the generator, the field
  editor, the renamer, the exporter, the deduplicator and the online import.
  (#169)

- The browser-development mock counts its cover images the same way, so a plan
  description read there matches what the real backend produces. (#170)

- **The tempo never reached a FLAC or an Ogg file, and the label never reached
  an M4A.** Both were written under a tag item that only ID3v2 (and, for the
  tempo, MP4) can hold, and a tag save silently discards an item the format has
  no field for — so the value was simply absent afterwards, with no error
  anywhere. The write path now picks the item each tag type actually knows:
  `TBPM`/`tmpo` for the tempo where they exist and plain `BPM` on Vorbis, the
  label under the key MP4 maps, and the year under APE's own. Files already
  written this way are unaffected; re-saving them fills the missing values in.
  A new test asks the tag backend directly, for every field and every tag type,
  whether the value can be stored at all, so this class of silent loss cannot
  return unnoticed. The tempo and the musical key remain unwritable on APE tags
  (Musepack, Monkey's Audio, WavPack), which map neither. (#165)

### Changed

- A Beatport search now cleans the query before sending it. The store takes one
  free-text box and matches it loosely, so the `-` between artist and album, and
  disc markers like `CD1` that a folder name carries, were matching as content
  and burying the release actually being looked for. Punctuation becomes spaces
  (apostrophes are dropped, so `90's` stays one word) and disc markers are
  removed. Only this source is affected — the other two take structured fields.
  (#168)

- Reworded the provider-boundary module comment so it makes its point about
  crate isolation without naming a third-party application. (#163)
- Swept the rest of the committed text for the same slip: four code comments,
  the architecture document (including its prior-art section, now written as
  classes of tool rather than a list of products) and three older changelog
  entries no longer name comparable applications. (#164)

## [0.4.0] - 2026-08-13

### Added

- **A file can now carry several images, each saying what it depicts.** The
  model held exactly one picture — the front cover — so a release's back cover,
  disc scan or leaflet could not be kept even though every tag format allows
  them, and opening such a file and saving it dropped all but one. EDITOR › Cover
  art keeps the well for "the cover" and gains a strip below it listing the rest:
  each image with its type (front, back, disc, leaflet, artist, label logo, icon,
  other), a grip to reorder, and a ✕ to remove, plus **Add image…**. Embedding a
  picked, dropped or fetched image now replaces the *front* one and leaves the
  others alone, rather than throwing the set away.

  The strip appears only when every selected file carries the same set — same
  images, same types, same order — because with anything less there is no single
  set to edit. Every edit stages the whole revised set as one change, which is
  also exactly what undo writes back. A journal written by an older build still
  rolls back: its single old/new pair reads as a one-image set. (#56)

- **Reorganize can file tracks into a folder outside the opened library, and can
  copy instead of moving.** The target path was always built under the open
  library, so the workflow this feature is most wanted for — an unsorted folder
  that gets tagged and then filed into the real library, which lives somewhere
  else — could not be expressed at all. RENAMER › Reorganize now has an **Into**
  destination (empty = the opened library, exactly as before), a **Move / Copy**
  choice, and a **tidy up empty folders** option that removes the folders a move
  leaves behind. A copy leaves every source file untouched and undoing it removes
  the copies; undoing a move puts the emptied folders back so the files have
  somewhere to return to.

  Writing outside the library widens a deliberate safety boundary, so it is
  widened deliberately: the destination is only ever a folder you picked in the
  chooser — never something read out of a mask — and a plan aimed anywhere else
  is still refused wholesale before anything is written. The roots a batch was
  applied under are recorded with it, so a reorganize into an external folder is
  still undoable in a later session, when the app no longer knows about that
  folder. History lists a batch by where its files came from rather than where
  they went, so an external reorganize does not vanish from it. (#153)

### Removed

- **TAGGER › FROM NAME no longer has a cleanup chain of its own.** It had one
  because the values a mask extracts exist nowhere yet, so nothing that read the
  file could tidy them. A chain now runs over the staged plan instead, which
  does that job one step later and does it for every flow that produces values,
  so keeping a second copy in one panel was two mechanisms for one idea. The
  panel is back to the pattern and its read-out; cleaning up is **Preview tags**,
  then **Clean up** on the preview bar. The read-out now shows what the mask
  actually reads, raw — there is no plan to clean while a pattern is being
  typed, and a pattern is tuned against what the name says. A chain saved under
  the old panel is dropped; the saved action groups it could load are untouched
  and still there in GENERATOR. (#159)

### Added

- **A rule chain can now run over the staged changes, not just over what is on
  disk.** Every flow that produces values needs the same second step — clean
  them up — and that step could only ever read the file, so producing and
  cleaning meant writing first and transforming afterwards: two previews, two
  Applies and two undo entries for what was one operation. Values that exist
  nowhere yet, like tags a mask has just read out of a file name, could not be
  cleaned at all. While a plan is staged, the chain reads the plan instead: each
  group sees the value the plan proposes for the field it is scoped to, and the
  revised plan replaces the staged one, so it stays one Apply and one undo entry.
  The floating diff bar gets a **Clean up** button that opens the same chain the
  toolbar wand does — one chain, one set of rules, two ways in — and the panel
  says which of the two it is about to act on. A cleanup that lands back on the
  file's current value stops being a change and leaves the plan; a file-scoped
  chain revises the rename the plan proposes rather than adding a second one,
  and the sidecar files follow the revised name. (#142)

### Fixed

- **The Groups menu no longer opens off the bottom of the window.** It was
  positioned by CSS, always below its button, which is fine for a toolbar and
  wrong for the two places the button now sits low on screen: FROM NAME's pinned
  footer, and the transform popover when that is anchored on the floating diff
  bar. In a 920px window with only two saved groups the menu already ran 29px
  past the edge; with a real shelf of saved groups plus the built-in ones, most
  of the list was unreachable. It is now placed against its button from JS and
  flips above it when there is no room below — the same treatment the placeholder
  reference and the transform popover already had, now one shared helper. It
  follows the button when the panel behind it scrolls, and the toolbar menus,
  which have room below them, are left as they were. (#160)
- **A track's several artists or genres are no longer silently reduced to the
  last one.** Both ID3v2.4 (several values in one frame) and Vorbis comments (a
  repeated key) can say a track has two artists, and reading such a file kept
  only whichever came last — so the file looked wrong, and any edit at all, even
  to an unrelated field, wrote that single value back over all of them. The
  extras were gone with no sign they had ever been there. Multiple values now
  reach the app as one string joined by a separator (`; ` by default,
  configurable under Settings › Tag defaults) and are written back out as
  separate values: separate comments in a Vorbis file, one properly formed
  multi-value frame in an ID3v2 one, not the out-of-spec duplicate frames most
  players ignore. The joined form is the canonical one, so the table, masks and
  exports show and use it with no special handling. Only Artist, Album Artist,
  Genre and Composer are treated this way — splitting any other field would turn
  a title reading `Hello; Goodbye` into two titles. Verified on a real file
  tagged by other software: two artists in one frame read back joined, an
  ordinary title edit left the frame byte-identical, and the ReplayGain data
  survived. (#46)

### Changed

- **TAGGER › FROM NAME now cleans up its extracted values with the same rule
  chain and action groups as GENERATOR.** The panel had a replacement table of
  its own: two mechanisms for one idea, in neighbouring panels, and the flat
  table could only ever do a literal find-and-replace over every value at once.
  It now shows the same rule cards — find and replace with regex and whole-word,
  change case, remove diacritics, transliterate either way, key notation — and
  the same Groups popover, backed by the same saved groups in settings.json. A
  group's scope is read here as *which extracted value* it acts on, so ticking
  one scoped to Artist and another to Title gives per-field cleanup, which the
  table could not express at all. The live read-out follows the chain as it is
  edited, and the chain persists across sessions like the pattern does; a
  replacement table typed under the old panel carries over as ordinary replace
  rules. Groups scoped to the file name or its extension are hidden, since
  neither exists among the values a mask extracts. (#144)

### Fixed

- **The Folder name and File name query presets no longer search for
  underscores.** Downloaded music is routinely filed as
  `various_-_la_bush_-_music_from_the_temple_of_house_(as_5606)_(1996)`, and that
  string was handed to the provider verbatim — where it matches nothing, which
  reads as "this release isn't in the database" rather than "that isn't a query".
  The presets exist to save typing and were making you retype the whole thing.
  Both now replace underscores with spaces and collapse the result. Verified
  against the live search: the raw folder name returns no hits, the normalised
  one returns the right release. Dots are deliberately left alone, since they
  carry meaning in `Ltd.` and `Vol. 2`, and the tag-derived presets are untouched
  — an underscore in a tag was put there on purpose. (#158)

### Changed

- **A single-disc release now imports as disc 1 of 1.** Writing no disc at all
  when a release stated none was too blunt: a release whose format quantity reads
  1 is not silent about the disc, it says there is exactly one, which puts every
  track on disc 1. The effect was an ordinary single-CD album importing with an
  empty DISC column beside files that do carry a disc, sorting and grouping as
  missing rather than as one. The count is what licenses it — on a release
  stating two or more discs, a track whose position names no disc is genuinely
  unplaced and is still left alone, and a release stating no count at all still
  writes nothing. The per-field switch in Settings › Online import turns it off
  for anyone who would rather not have disc numbers at all. (#157)
- The folder-name fallback for a disc now only accepts 1–99. Box sets do not
  reach three digits, so a larger number means the keyword happened to be
  followed by digits about something else — a directory named
  `…-single-disc-99831-…` was reading as disc 99831. (#157)

### Fixed

- **Column layout persists again, and header-grip resizing works again.** Three
  constants — the two storage keys and the minimum column width — were left
  behind in `app.js` when their users moved into their own modules, so in
  `columns.js` and `tablegestures.js` they were undefined identifiers. Dragging a
  grip threw on the first mouse move and the column never changed width; saving
  and loading the column set and widths threw inside `try` blocks written to
  tolerate an unavailable `localStorage`, which swallowed the error and returned
  silently. The effect was that which columns you show, their order and their
  widths were all discarded on restart, and it looked like a feature that had
  never been finished rather than one that had broken. The constants now live
  with the code that uses them, and those `try` blocks have been narrowed to the
  storage call they were meant to guard, so the next mistake of this shape is
  loud instead of invisible. (#155)

### Added

- **The transform chain is reachable from any mode.** A wand button in the
  toolbar opens the GENERATOR rule chain as a popover, so a cleanup can be
  composed and run without leaving the mode that created the mess — which is
  almost always where it was made. Fixing the case of tags just read out of file
  names in TAGGER previously meant switching to GENERATOR, re-selecting the
  intent, and coming back. It is the same chain rather than a second copy: the
  panel block is moved into the popover and back out again, so one set of rules
  and one set of controls exist and the two entry points cannot drift apart.
  Saved action groups come with it. Preview closes the popover and stages the
  diff on the table behind it; an error leaves it open so the chain can be fixed
  where it stands. The button is hidden in GENERATOR itself, where the chain is
  already on screen. (#149)

- **A multi-disc release now imports with its disc numbers.** The disc was only
  ever derived from a vinyl side letter, so a 2×CD imported as if it had no
  discs at all — every track landed with no disc, and reorganizing by
  `%disc%/%track%` had nothing to work with. Both providers state it and both
  were being dropped: Discogs encodes the disc in the track position (`1-05`,
  `CD1-3`) on a flat tracklist, and MusicBrainz keeps it as the medium, which was
  thrown away when the media were flattened into one track list. Both are now
  read, along with the disc count — Discogs' format quantity (`2×CD`), the number
  of MusicBrainz media — written as the "of N" half of the pairing. Failing both,
  the file's own folder is used as a last resort (`CD2`, `Disc 3`), but only when
  the file has no disc yet, and only on a real keyword: a folder that merely ends
  in a number is not a disc, since compilation series are routinely filed as
  `… (1996) 2` where the 2 is the volume. A vinyl side is still a side, not a
  disc, and mapping one to the other stays the explicit per-import toggle it was.
  Nothing is written when a release states nothing — a single-CD album gains no
  disc tag, and no lone `disctotal` of 1 either, since a disc total with no disc
  number to complete says nothing. (#146)

- **A placeholder reference inside the app.** Every pattern box — Rename by
  mask, Reorganize into folders, Tags from the file name, the Report export —
  gets a **?** button that opens the full list: every placeholder the parser
  accepts, grouped into Tags / File / Technical / Special, one line of
  description each, and the grammar (`%field:2%`, `[…]`, folder separators,
  quoted literals) below it. Clicking one inserts it at the caret rather than at
  the end, since a pattern is usually edited in the middle, and a filter box
  narrows the list. Hovering a table column header now names the placeholder
  that addresses that column, so the table answers the question where it is
  asked. Previously the only list inside the app was one hint under the RENAMER
  box that named nine of the nineteen tag fields — and `%catalognumber%` was not
  among them, which left guessing at `%catno%` or `%cataloguenumber%` as the only
  way to find it, and left anyone offline with no way at all. That hint has been
  rewritten to point at the button. The list is built from the same tables the
  parser reads, so a name it shows is by construction a name that parses, and
  the tests fail if the two ever disagree. (#148)

- **Masks can now address the file, not just its tags.** Sixteen new
  placeholders: the path ones — `%filename%`, `%fileext%`, `%filenameext%`,
  `%filepath%`, `%foldername%`, `%foldername2%`, `%foldername3%` — and the
  technical ones, which carry a leading underscore to mark them as properties of
  the audio rather than of the file's place on disk: `%_length%`,
  `%_length_sec%`, `%_bitrate%`, `%_samplerate%`, `%_channels%`, `%_codec%`,
  `%_filesize%`, `%_filesize_bytes%`, `%_filedate%`. They work anywhere a mask
  does — rename, reorganize, report — which is what makes an export like
  `%artist% - %title% [%_bitrate%kbps %_length%]` expressible at all, and what
  lets a rename keep the folder a file came from. All of them are render-only,
  for the same reason `%side%` is: there is no tag to read a bitrate back into,
  and pulling `%filename%` out of a filename says nothing, so a mask carrying one
  is refused by FROM NAME rather than quietly matching. A value that isn't
  available renders as empty instead of failing the file — an unreadable
  property, a folder level above the root — so a pattern stays usable across a
  mixed selection. Duration is `m:ss`, size is human-readable, and the date is
  UTC so the same file renders the same name on any machine. The two that cost
  a read (a probe for the audio properties, a `metadata` call for size and date)
  are only paid for by patterns that actually ask for them, so the ordinary
  tags-only mask is exactly as fast as before. (#147)

- **Tags can now be read out of the file name.** The mask grammar has always
  been bidirectional — the same pattern that renames a file from its tags can
  read tags back out of a name — but only the renaming half was ever reachable,
  so a library that arrived as `01 - Artist - Title.flac` with empty tags could
  be renamed and not tagged, which is backwards: the names already held the
  metadata. TAGGER gets a third sub-tab, **FROM NAME**, beside ONLINE and
  EDITOR, since tags are the outcome. The same placeholders as RENAMER, plus
  `%skip%` for a run of text that maps to no tag, and separators to reach into
  the folders — `%albumartist%/%album%/%track% - %title%` matches one folder
  level per separator, because that is where the artist and album usually are.
  Under the pattern box a live read-out shows the string being matched and what
  the pattern pulls out of it, so a mask can be tuned without staging anything.
  Pressing Preview produces an ordinary plan: the same in-table diff, the same
  Apply, the same undo. A name that doesn't fit the pattern is left alone
  rather than failing the batch, and a value the field can't hold — a vinyl
  `A1` as a track number — is flagged in the diff instead of being written.

- **FROM NAME gained a replacement table.** Names carry their separators as
  junk, so `the_x_factor` was landing in the Artist tag verbatim, and fixing it
  meant a second pass — extract, apply, then a GENERATOR chain over the same
  files — two plans and two undo entries for what was one operation. A small
  table under the pattern box now runs literal find-and-replace over every
  value the mask extracts, before it becomes a change. It starts with the row
  everybody needs, underscore to space, which is an ordinary row and can be
  deleted. The live read-out shows the replaced values, since that is what
  would be written, and the pattern and the table both come back next session.
  Regex and whole-word matching stay in GENERATOR: this is the quick pass, not
  a second transformation engine. (#141)

- **A stated width now splits values that run together in a name.** Real
  numbering packs the disc and the track into one run — `101_artist_-_title` is
  disc 1, track 01 — and the pattern for it, `%disc:1%%track:2%`, was rejected
  as ambiguous. That rejection is right for `%disc%%track%`, where nothing says
  where one value ends (#65 refused to guess), but a width written out says
  exactly that, and the extract direction was throwing the information away.
  Widths stated in the pattern are now fixed lengths when reading a name;
  adjacent placeholders are refused only when neither of the pair states one.
  A width the parser supplies itself is unchanged — `%track%` pads to two
  digits when renaming and still matches a plain `5` when reading — and on the
  integer fields a fixed-width run has to be digits, so a pattern that doesn't
  meet a number there misses cleanly instead of capturing two letters as a
  track number. (#140)

- **A file-extension transform scope.** Rules could reach every tag field, one
  tag field, or the file name's stem — the extension was the one part of a
  file's name nothing could touch, so retyping a shouty `.FLAC` meant a rename
  mask, which rewrites the stem along with it. `File extension` is the mirror
  image of `File name`: the chain sees the extension without its dot and the
  stem is carried through untouched. The result is an ordinary rename plan, so
  preview, apply, undo and sidecar carry-along work as they already do. An
  extension that would come out holding a separator or a dot is refused — that
  moves the file or changes how many extensions the name has — and a file
  without an extension is skipped rather than given one.

- **Eight transformation presets now ship with the app**, instead of the shelf
  starting empty and every chain having to be built by hand: Standard values,
  Discogs cleanup, Normalize english, General Latin, No dash, Lower case, File
  extension and FTP format. They are ordinary action groups — same steps, same
  scopes, run through the same preview and undo — except that they live in the
  app rather than in your settings, so they can't be deleted and can't drift.
  Load one to copy its steps into the chain, edit them and save under your own
  name; the preset stays as shipped. Every one is a chain you could have built
  yourself: none of them needed a rule kind that didn't already exist.

- **Reverse transliteration — Latin back to Russian Cyrillic**, for tags that
  arrived already romanized by a ripper or an earlier tagger. Reversing a
  romanization is guesswork, so the step is built to be wrong as rarely as
  possible: longest run first, so `shch` is щ before `sh` reaches ш; and a word
  is all-or-nothing, left in Latin if any letter has no Cyrillic reading. That
  is what keeps "Jazz" and "The" from turning into "Jазз" and "Тхе". What the
  forward direction discarded stays discarded, and the rule card says so
  outright: `ъ` and `ь` romanize to nothing, `й` and `ы` both come back as `й`.

### Changed

- **The frontend is a set of modules rather than one 6,700-line file.** Every
  feature area — the player, the settings sheet, ONLINE, the field editor,
  GENERATOR, RENAMER, the exporters, the deduplicator, cover art, FROM NAME,
  the columns, grouping, the drag gestures and the browser-only mock — is its
  own ES module now, and the state only one of them uses is private to it. No
  behaviour changed; this is a move, not a rewrite. What it buys is that the
  next change to one panel can no longer quietly reach into another. (#143)

- **Action groups run as a checklist rather than one per click.** A cleanup is
  usually two or three groups in a row, and running them one at a time meant
  previewing and applying each in turn. Each row is now a tick, the group's
  name over **the scope it acts on**, and Load; the footer runs everything
  ticked, in list order, as a single plan. This also fixes a way the old
  behaviour was simply wrong: run separately, each group was computed against
  the file on disk, so lower-casing the file name and then rewriting its
  extension had the second change silently discard the first. Composed, they
  end in one rename.

### Fixed

- **A transform that changes nothing now says so**, instead of reporting
  `TypeError: Cannot read properties of null (reading 'changes')`. The message
  was already written; it just couldn't be reached. An empty plan makes the
  preview leave the diff state, which clears the staged plan, and the line that
  builds the toast was still reading it. Both the rule chain and the group
  checklist reported it. (#145)

- **The Groups popover was clipped by the panel it opens in.** It is
  right-aligned like every other menu of its kind, which suits a button near
  the right edge but not this one, at the left of a narrow column — the menu
  ran past that column's edge and was cut off there. Previously that cost the
  footer's text box; with a list of named presets it would have cost the names.

## [0.3.0] - 2026-08-08

### Added

- **The player grew the controls it was missing: Previous, Next, Repeat and
  volume.** Prev/Next step through the table's visible order; Repeat has three
  states — off, repeat all (wrapping at the end of the list) and repeat this
  track, shown by the icon tinting and a small "1". Volume gets a slider and a
  mute toggle that remembers the level to come back to, persisted between runs.

### Changed

- **Grouping moved to an icon button with a structured menu.** The labelled
  select spent about 130px of the toolbar on a list that runs to every modeled
  field, with no ordering to it. The menu now promotes the keys actually reached
  for — None, Folder, Release id, Artist, Album, Album Artist — above a
  separator, with the remaining fields below, and ticks the active one. The
  current key stays answerable without opening anything: the table renders group
  headers, and the button tints while grouping is on.

- **Clear tags is reachable from the table toolbar**, instead of only from
  EDITOR. Same operation, unchanged in scope: modeled text fields only, cover
  art and DJ cue points kept, and staged as a preview so Apply/Discard still
  gates it. It sits at the end of the row behind a divider, because everything
  to its left configures the view while this one acts on the selection.

- **The player row now appears with a track and leaves with it.** It used to be
  revealed on the first playback and then stay for the rest of the session,
  spending a footer row on a bar reading "No track loaded" — deliberate, so a
  Play control was always on screen. The row now comes and goes with playback
  and the status bar carries the Play control while it's down, so nothing is
  lost and the row isn't standing rent-free.

- **The player names the track from its tags** — "Wish Mountain — Radio" rather
  than "102_wish_mountain_-_radio.mp3" — falling back to the file name when the
  tags are empty.

### Fixed

- **Changing Repeat mid-track had no effect until the track after next.** The
  backend asked for the next track the moment playback began, so the following
  source was already appended to the audio sink seconds in — and an appended
  source can't be taken back. Switching to "repeat this track" was therefore
  ignored: the current track ended, the next one started, and only *it* went on
  to repeat. The queue is now primed a few seconds before the end of the track
  instead of at its start, which leaves the decision open for practically the
  whole track while still being ample lead time to stay gapless.

- **Auto-advance stopped at a group boundary.** The "next visible row" walk
  counted every table row, so with grouping on it landed on a group header —
  which carries no path — and playback simply stopped rather than continuing
  into the next folder. It now steps over headers and collapsed rows.

- **The seek slider changed size with every track.** The track name shared its
  row and was sized by its content, so the slider absorbed whatever was left:
  268px wide for a short title against 112px for a long one. Beyond the layout
  jumping on each advance, that changed how much time a given drag distance
  covered. The name now occupies a fixed column and ellipsises, so the slider
  keeps its geometry.

## [0.2.0] - 2026-08-07

### Added

- **One bundled type superfamily for portable, legible text.** UI text now
  renders in **IBM Plex Sans** (weights 400 / 600 / 700) and the optional
  condensed table font in **IBM Plex Sans Condensed**, both bundled as
  Cyrillic-covering woff2 subsets (`app/ui/assets/tagrex-sans*.woff2`,
  `tagrex-ui-condensed.woff2`). Type now looks identical on macOS, Linux and
  Windows instead of drifting across each OS's system sans, and stays fully
  offline. The disambiguating **JetBrains Mono** is kept for the aligned data
  columns, so the app reads as one system with a deliberate mono exception.
  `--font-ui` leads with the bundled face and gains a real Linux fallback
  (Cantarell / Noto Sans) before the generic. This lands the bundled condensed
  face the table toggle had been falling back to a system face for (#100). All
  faces are OFL 1.1, subset to Latin + Latin-ext + Cyrillic + digits + the
  punctuation common in filenames.

- **Settings › LAB — a section for typography still being trialled.** Marked
  _experimental_ and stated as such, so it's clear these may change or be
  dropped rather than sitting among settled preferences. It collects the value
  font (moved out of Display) and the table font size, and adds two new knobs:
  a **tracklist font size** (10–16px, default 12) and a **release badge font**
  (mono or sans) for the catalogue-number and track-count badges. All apply
  live.

### Changed

- **Release-card toolbar rebuilt around what each control actually is.** The row
  held six lookalike buttons mixing three different kinds of thing. **Enable all
  / Disable all** weren't actions at all but a scope, so they become a single
  master checkbox — tri-state, showing whether all, some or none of the tracks
  are on — moved into a new sticky tracklist header where it shares a column
  with the per-track boxes and lines up with them by construction, taking the
  `N / M selected` tally with it. **Save cover / Save all (N)** were one call
  with a boolean, so they become one narrow artwork button carrying the image
  count, with the variants on its caret. **Expand all / Collapse all** are a
  state toggle, so they become one icon button offering whichever move the
  current state allows. The mode-panel collapse button joins Undo and Settings
  in the top bar instead of sitting alone at the end of the mode-tab row.

- **Cover resolution now qualifies the action it belongs to.** The row printed
  `600×594 · 12 images`, which read as a property of the whole set; the figure
  is in fact the primary image's, the one `Save as folder.jpg` writes and
  `Embed cover` embeds. It moves onto that menu item and the button's tooltip,
  and the loose readout leaves the row.

- **Search and results columns line up.** The results pane reserves a scrollbar
  gutter, so its contents sat 11px further left than the search controls above
  (25px vs 14px from the panel edge). The scrollbar width is measured once into
  `--sb-w` — zero on overlay-scrollbar platforms — and the header reserves the
  same gutter, so the two edges agree everywhere.

- **One control tier and one type rule inside the release card.** The card's
  toolbar ignored the design system's control heights entirely — `.btn-sm` set
  only padding, so height fell out of the content and a single row held 18.5px,
  21px and 24px controls at three different type sizes (10 / 11 / 12px), with
  mono and sans alternating on no stated rule. Every control in that row is now
  pinned to `--ctl-h-sm` (24px) at 11px — the tier the Label · cat# select in the
  same card already used — and the card follows one rule: **sans for chrome and
  labels, mono for data and identifiers**, at two sizes (11px dense layer, 12px
  card title). The catalogue/track-count badges go 10px → 11px and the tracklist
  rows 11px → 12px. **Preview edits** is brought onto the standard 28px / 12px
  tier: it had no height of its own and inherited the status bar's 11px, so in a
  narrow bar its label wrapped to two lines and the button stood 43px tall.

- **Settings › Display now picks the value font app-wide: Mono / Sans /
  Condensed.** The old **Condensed table font** checkbox only ever restyled the
  file table, and offered no way to drop the monospace look elsewhere. It is
  replaced by a three-way segmented control (styled like Theme, and live — the
  swap applies on click, not on Save) whose choice redefines the bundled-mono
  token itself, so every value surface follows it: the file table, the release
  tracklist, deduplicator paths, rename/export pattern fields and the editor
  inputs. **Mono** (default) keeps columns aligned and `0`/`O` distinct;
  **Sans** renders values in the same IBM Plex Sans as the rest of the
  interface; **Condensed** fits more in before a value truncates. An existing
  condensed preference migrates to the new setting automatically — note it now
  applies everywhere, not just to the table.

- **Palette nudged to clear WCAG AA in both themes.** The dark-mode accent fill
  is darkened (`#0d8f6a` → `#0b7d5c`) so white primary-button labels pass AA
  (they were at 4.07), light muted text is darkened (`#6b7280` → `#636b76`) for
  margin over the panel colour, and the dark diff/success green is softened
  (`#4ade80` → `#3fca74`) so its weight matches the light theme. Accent-as-text
  (`--accent-ink`) is unchanged, and the accent stays anchored to the brand
  green — a contrast tune-up, not a rebrand.

## [0.1.0] - 2026-08-06

First tagged release. Everything below is the work that brought the editor to a
usable cross-platform state; subsequent entries will accrue under _Unreleased_.

### Added

- **Sidecar files follow a rename or move** (#58). When a rename/move relocates a
  track, files sharing its name — `.lrc` lyrics, `.cue` sheets, `.txt` notes,
  per-track cover images — now travel with it and are restored alongside it on
  undo (they're journaled as part of the plan). Sidecars are shown on the staged
  row as a "+N sidecars" badge that names each pair on hover, and an existing
  file at the destination is never overwritten — the whole plan is rejected
  instead. A new **Settings › Files** section toggles the behaviour (on by
  default) and edits the extension set (default `lrc cue txt jpg jpeg png`);
  matching is case-insensitive. Extends the folder-restructure work in #37.

### Changed

- **Group the table by any tag field** (#43). The Group control offered only
  Folder / Artist / Album / Release id; it now lists every modeled field
  (Composer, Year, BPM, …) alongside those, so a column you add is groupable the
  same way the built-ins are — finishing the configurable-columns work. Empty
  values bucket under a friendly `(no <field>)` header, and an unknown persisted
  choice falls back to Folder.

- **EDITOR tag fields split into Core / Standard / Advanced** (#136). The form
  crammed every field into one flat, ellipsis-truncated list, so long names were
  silently cut (`OriginalMediaT…`, `ReplayGainAlbu…`) and raw technical keys
  (`DISCOGS_RELEASE_ID`, `REPLAYGAIN_*`, `1T_TAGGEDDATE`…) sat among the friendly
  fields. Fields now live in three groups that share one label-left / field-right
  layout: **Core** (the everyday fields), **Standard** (curated known fields,
  with a dictionary that promotes recognised technical frames under friendly
  names — Audio file URL, ReplayGain (album), Discogs Release ID…), and a
  collapsed **Advanced** holding whatever raw keys remain. Labels wrap in a
  slightly wider column instead of truncating (full name on hover), so nothing is
  clipped. Track and Disc render as one combined row of number/total pairs
  (`Track [n] / [total]   Disc [n] / [total]`), which added a first-class
  **disc-total** tag field to the backend so the "of N" half has somewhere to
  write. The whole form is denser — compact numeric boxes and shorter input rows
  — with the text size left unchanged.

- **Cover-art buttons share one size** (#134). Set one… / Remove all / Export and
  the full-width Use folder image were 10px vs the base 13px; they now sit at a
  consistent 12px with matching padding, so the section reads as one button
  group.

- **One focus outline across form controls** (#135). Focus now shows a single
  accent ring that hugs the control's contour — no gap, following its rounded
  corners — on every control alike. Before, a focused field drew an accent border
  _and_ an offset ring (a confusing double outline with a gap), and a clicked
  `<select>` fell back to WKWebView's own tight ring — the provider `<select>`
  also re-declared its border at ID specificity, which beat the shared focus rule
  and left it grey. The `--ring` dropped its `--bg` offset layer, the
  accent-border-on-focus is gone (the ring alone is the indicator), the native
  outline is suppressed, and the provider select inherits the base treatment.

- **A minimal right-click menu replaces the webview's native one** (#132).
  Right-clicking the app no longer pops _Reload / Inspect Element_ and the wall
  of macOS text services; over a text input or an editing tag cell a compact
  **Cut / Copy / Paste / Select All** menu shows instead, and elsewhere
  right-click does nothing. On macOS this also stops a Ctrl-click (an OS-level
  right-click) from opening a menu — the additive selection modifier there is ⌘.

- **Shift on the file table now range-selects, without the blue text drag**
  (#131). Shift-clicking a row or a group header extends the selection from the
  anchor through the click, selecting everything in between (⌘/Ctrl stays
  add/toggle). The browser's native text selection no longer paints over the
  cells while modifier-clicking.

- **Double-clicking a group header selects just that folder** (#130), replacing
  the selection instead of adding to it, and **expands the group** so the choice
  is visible. Hold **⌘/Ctrl/Shift** (with a click or double-click) to add a
  folder to the current selection instead. A plain single click on a header still
  does nothing, so a stray click can't wipe the selection.

- **Folder group headers show the path from the session root** (#129), e.g.
  `Album/CD1` instead of a bare `CD1`, with files directly in the root under the
  root's own name. Nested folders now read as a tree and same-named subfolders
  are told apart.

- **Only the first file is selected when a session opens** (#128), instead of the
  whole library. This stops an operation from silently spanning every file, and
  matches how comparable taggers behave. The user then picks what to act on — a
  row, a Shift-range, a whole folder via its group header, or the header
  select-all box. Applies to Open, Browse, and drag-and-drop alike.

### Added

- **Drop an image onto the window to embed it as the cover** (#133), now working
  in the packaged app. The cover well's embed-on-drop previously relied on HTML5
  file DnD, which Tauri's `dragDropEnabled` suppresses — so it only worked in the
  browser dev mock. The single native `tauri://drag-drop` listener now routes a
  lone image (any drop location — an image can't be "opened") to embed it into
  the selection, via a new `read_cover_image` backend command feeding the usual
  preview → apply → undo; everything else opens as a library/file-set.

- **Drag-and-drop folders and files onto the window** (#127). Dropping content
  onto the app now opens it directly, alongside Browse / Open. **A single folder**
  opens as a library (recursive scan, as before). **Files, several folders, or a
  mix** open a **file-set** session that lists and operates on *only* those files
  — each dropped folder is expanded into its audio files, loose files are kept as
  they are, and writes stay confined to the files' common ancestor. In a file-set
  the table groups by drop origin: **each dropped folder is its own group**, and
  loose files collect under a **`Files`** group. A dashed overlay cues the drop
  while dragging.

- **Named action groups: save and replay a transform chain** (#57). The GENERATOR
  transform chain can now be saved as a **named group** and re-run over any
  selection in one go — the whole group previews and applies (and undoes) as one
  batch, like a single transform. Groups persist in `settings.json` (a new
  **Groups** popover: Run / Load / Delete + save-current-as). Each step also gets
  an **enable/disable** toggle, so a step can be kept in the chain (and the saved
  group) but skipped.

- **HTML and XML exporters** (#42). The EXPORTER gains two formats beside
  Playlist / CSV / Report: **HTML** writes a self-contained, styled table (no
  external assets — opens in any browser) and **XML** writes a `<library>` of
  `<track>` elements (one child per non-empty tag, plus file + path). Both share
  the CSV column set and are pure, tested string builders confined to the library
  root like the other exporters.

- **Release card: cover resolution, and save cover / save all images** (#102).
  An expanded release now shows its primary cover's resolution and image count
  (e.g. `600×594 · 3 images`, from the provider's image data — Discogs reports
  dimensions, MusicBrainz doesn't). **Save cover** writes the primary image next
  to the selected tracks as `folder.jpg` (the name the app auto-reads as external
  art); **Save all** writes every image (`folder.jpg`, then `cover.jpg`,
  `cover-1.jpg`…). Existing files prompt an overwrite confirmation before
  anything is written. Backed by a new `save_release_images` command confined to
  the open library root.

- **Transliterate non-Latin scripts to Latin** (#72, GENERATOR transform). A new
  **Transliterate to Latin** transform step maps Cyrillic and Greek onto Latin
  (`Пётр → Pyotr`, `Ελλάδα → Ellada`) and composes into the same chain as
  replace / case / diacritics. It's distinct from **Remove diacritics** (which
  only strips accents off Latin letters): this maps a different alphabet.
  To-Latin only; per-script tables (BGN/PCGN-style) make adding another script a
  data-only change.

- **`%skip%` discard placeholder in filename→tags masks** (#70). The mask engine
  gains `%skip%`, which on the *extract* direction matches and throws away a run
  of text (filename junk that maps to no tag) and may repeat. It's the mirror of
  the render-only `%side%`: a mask carrying `%skip%` is extract-only, so the
  render direction refuses it with a clear message. (Core engine + tests; the
  filename→tags UI that will use it is a separate piece.)

- **Click a release's catalogue number to open its provider page** (#92). The
  accent-tinted catalogue segment of the release badge is now a link: clicking it
  opens the Discogs / MusicBrainz **release** page in the system browser. A new
  `open_release_page` command builds the URL from a hard-coded host plus a
  charset-validated id, so only provider release pages can ever be opened.

### Fixed

- **The Undo button no longer reverts to a text label after opening a library**
  (#119, regression from #115). The icon-only Undo control was overwritten with
  "Undo (N)" text as soon as the history refreshed; the batch count now lives in
  its tooltip / `aria-label` and the icon stays put.

- **Mode-panel selection counts stay in sync.** The GENERATOR and EXPORTER panel
  headings ("Number tracks — N selected", "Transform — N file(s)", "Export — N
  track(s)") only recomputed their count when you entered the mode, so changing
  the selection with the panel already open left a stale number. They now update
  live as the selection changes.

- The bottom **Play button no longer resumes the wrong track**. After pausing a
  track and then selecting a different one, pressing Play started the *paused*
  track instead of the newly-selected one. Play now pauses only while actually
  playing; when paused or idle it plays the current row (resuming when it's the
  same track, switching when it isn't).

- **Applying a change could silently drop the Year and Publisher**, even though
  the Preview showed them. Two ID3v2 round-trip bugs: (1) the year is a `TDRC`
  timestamp frame, which the writer didn't recognise as one of its own, so a
  file left with a stale or duplicate `TDRC` (e.g. two of them, from another
  tagger) leaked the old year back over the value just written; (2) lofty reads
  the publisher frame (`TPUB`) back as `Label`, so a written Publisher never
  round-tripped and vanished from the column. Both now persist correctly.

- **Import: artist names now use the Discogs release credit.** The importer took
  the canonical artist `name`; it now prefers the release-specific name variation
  (`anv`) when present — how the artist is actually credited on that release
  (e.g. `Wishmountain` → `Wish Mountain`) — and honours the `join` between
  credits (e.g. `Zolex Presents Carat Trax 3`). This stops needless changes to
  artists that already match the release credit.

- The **Catalogue #** change now appears in the Preview diff after importing a
  release. The diff only rendered a column for a fixed set of known extra fields
  and silently dropped any other change — catalogue number was written but never
  shown. It's now in that set (labelled "Catalogue #").

- Grid tiles no longer show a strip under the cover art. The cover image was
  rendered inline, leaving a baseline gap that revealed the striped placeholder
  below it, and a divider border added to the effect — the image is now a block
  and the divider is gone, so the art meets the info cleanly.

- The media badge no longer disappears when a release card is expanded — swapping
  in the full-resolution cover on expand used to overwrite the whole cover well
  and wipe the badge with it.

- The **GENERATOR rule chain** now reorders with the same pointer-based drag as
  the other lists (#88 follow-up), instead of HTML5 drag-and-drop that is
  unreliable in the app's WKWebView. Dragging a rule's grip moves it; the ↑/↓
  buttons stay as the fallback. This was the last list still on the old DnD.

- Native-app UI issues found in testing (#88). The **Columns** popover and
  **Read priority** list can be drag-reordered again — both used HTML5
  drag-and-drop, which is unreliable in the app's WKWebView, and are now on the
  same pointer-based reorder the file table uses. An **active segmented-control
  button** (EXPORTER format, Settings › ID3 version) no longer turns unreadable
  grey-with-white on hover — it keeps its accent and brightens. **List-view
  release cards** wrap the album title to two lines instead of truncating it
  with an ellipsis. The settings segmented controls no longer leave dead space
  after the last button. The side panel starts at 480px (min drag width 240px).

### Changed

- **The EDITOR's ADD FIELD control is compact and expand-on-demand** (#114). The
  always-present two-line block (lead label + name + Add + value) becomes a
  single quiet **+ Add field** affordance that expands into one inline row
  (name · value · ✓ · ✕) only when used, then collapses again — so it no longer
  competes with the field grid for space. Enter commits (staying open for
  several fields in a row), Escape or ✕ collapses, and the name input suggests
  the custom fields already present on the selected files.

- **The `Files (N)` label is gone; its count lives in the status bar** (#126,
  supersedes #121). The toolbar label duplicated the total already shown at the
  bottom, so it's removed and the status bar is now the single home for counts:
  `101 files · 15 selected`, or `12/101 files · 15 selected` under a filter. The
  toolbar controls (Group / Filter / Presets / Columns) left-align in its place.

- **Release badge padding evened out to 3px** (#125). A small follow-up to #124 —
  the segment padding was `2px 6px` (slightly letterboxed) and is now `3px` on
  all sides.

- **Release card: catalogue number and track count are one segmented badge**
  (#124). The two chips previously read as unrelated pills (one accent-filled,
  one hollow); they're now a single unit behind one unified border — an
  accent-filled catalogue segment and a neutral count segment split by a divider
  in the same border colour. Either stands alone (a release may have no
  catalogue number; the count fills in once fetched). Applies to the list card
  and the grid tile. Supersedes the #122 chip tweak.

- **Group headers label and separate their row count** (#123). A grouped file
  table showed a bare number after the folder/album/artist name (`music   3`);
  it now reads `music · 3 files` / `Artist · 1 file` — the app's standard mid-dot
  separator plus a pluralised label, so it's clear what the number counts.

- **Release card: the track-count chip now matches the catalogue chip** (#122).
  The `15 tracks` count chip read taller and chunkier than the `AS 5606`
  catalogue chip beside it (a 999px pill with wider padding vs a 4px rounded
  rect). They're now a true matched pair — identical height, font, padding and
  shape — differing only in colour (catalogue accent-tinted, count neutral).

- **The lone `Files` tab is now a plain label** (#121). With the Preview (#117)
  and Duplicates (#118) tabs gone, `Files` had nothing left to switch to, yet it
  still rendered as a clickable accent pill. It becomes a static, non-interactive
  label that still carries the track count (`Files (N)`); the dead `.view-tab`
  styling and its click handler are removed. The toolbar row (Group / Filter /
  Presets / Columns) is unchanged.

- **The Preview view dissolves into an in-table diff-state** (#117, third slice
  of the workspace redesign). A staged change plan no longer opens a separate
  mirror table behind a `Preview` tab — the file table itself shows the diff in
  place: changed cells light up (new value, with the struck-through old value on
  **Show old values**), a rename/reorganize renders the new name and folder in
  the File cell, and untouched rows recede. The sel column becomes the per-row
  **apply scope** (every change ticked by default; untick to narrow what a single
  Apply writes), marked by an accent bar on affected rows. A floating
  **Apply / Discard** pill carries the apply count and the plan name — nothing is
  written until Apply, and Discard / Apply / Undo all restore the plain table.
  The `Preview` tab is gone from the strip; `Files` remains. The whole
  preview → apply → undo safety gate is unchanged.

- **Release import moved to a header icon button** (#120). The
  "Import to selected files" action left the tracklist footer (which needed
  scrolling past every track) for a compact, accent-outlined icon — a left arrow
  toward the file table — in the release card's header, beside the expand caret.
  It appears only once the release is loaded and the card is expanded, and stays
  hidden while the tracklist is still being fetched.

- **Duplicate finding is now a top-level DEDUPLICATOR mode** (#118, fourth slice
  of the workspace redesign). The duplicate scan moves out of the
  `Files | Preview | Duplicates` view strip and becomes a mode tab of its own,
  alongside TAGGER / RENAMER / GENERATOR / EXPORTER: its criterion + **Scan
  library** controls sit in the right panel like every other mode, and the
  grouped, **read-only** results (each set badged with its copy count and matched
  key, behind a lock banner) take over the main area using the same table shell.
  The `Duplicates` tab is gone from the strip; `Files | Preview` remain.

- **Mode tabs now read as icon + label** (#116, second slice of the workspace
  redesign). Each top mode (TAGGER / RENAMER / GENERATOR / EXPORTER) gains a 16px
  icon beside its label so the bar is scannable at a glance and the icon carries
  the mode's identity. When the labelled tabs would overflow the bar the app
  drops to a **compact, icon-only** row (tooltip + `aria-label` keep the names) —
  the responsive headroom that keeps a fifth, longer mode from truncating.

- **One inline-SVG icon set, cross-platform native controls** (#115, first slice
  of the workspace redesign). Every unicode/emoji glyph in the chrome
  (`⚙ ⇥ ▶ ■ ✕ ☰ ▦ ▾ ⋮⋮ ▲ ▼`) is replaced by a single 16px inline-SVG set that
  paints in `currentColor`, so icons inherit theme + state and render identically
  across the three Tauri webview engines (WKWebView / WebView2 / WebKitGTK) —
  no more colour-emoji-vs-flat divergence or missing-glyph tofu on Linux. Native
  form chrome is normalized for the same reason: `<select>` drops its
  engine-specific arrow for our own muted caret (the open list stays native, so
  keyboard + screen-reader behaviour is unchanged), the search box hides its
  native clear glyph, and scrollbars render as a consistent thin overlay. Icon-only
  buttons carry `aria-label` + `title`.

- **EDITOR action buttons stay pinned** (#113). **Clear tags** and **Stage field
  changes** used to sit at the very bottom of a fully-scrolling panel, so on open
  they were below the fold. The tag fields and cover well now scroll inside the
  panel while the two actions stay visible as a pinned footer, mirroring the
  ONLINE panel's pinned head.

- Release-card tracklist: the **title · artist** column now sizes to the longest
  row and scrolls horizontally, while the **checkbox + track number** and
  **duration** columns stay pinned either side — so a long track/artist is no
  longer truncated. The middot between title and artist is more visible (was
  nearly invisible). The main file table's rows are also **more compact** (tighter
  row height and a smaller cell font), matching the tracklist's density.

- **Compact List-view release card** (#98, Design pass). The card is denser and
  more image-forward: the cover now fills the header's full height (a square
  driven by the text beside it) instead of a fixed 64px thumbnail; the header is
  three tight lines (catalogue no. + count · album title · album artist +
  country · year · format) instead of four; and the expanded tracklist is a
  tight table — a leading checkbox + track number, a combined **title · artist**
  cell (the per-track artist shows only when it differs from the album artist),
  and a right-aligned duration — with minimal row height. Grid tiles are
  unchanged.

- The window now opens at 1280×800 and can't be shrunk below that, so the layout
  always has room (was 1100×720, min 720×480).

- Aligned the heights of the Files-toolbar controls. The Group dropdown, Filter
  box and Columns button rendered at 28/26/24px because a `<select>`, `<input>`
  and `<button>` have different intrinsic heights; they (and Expand/Collapse) are
  now pinned to a single 28px. The Discard/Apply buttons were already the same
  height — the primary now also carries a defined edge so its solid fill no
  longer reads as taller than the outlined secondary.

- The track/disc count chip on release cards and tiles now uses the same
  monospace font and size as the catalogue-number chip next to it, so the two
  read as a matched pair.

- Release-card polish from testing. **List cards:** the cover is a bit larger
  (56→64px), the expand caret is bigger and highlights on hover/expand so it
  reads as a control rather than a hint, and the redundant "details…" row is
  gone (clicking the card still expands it). The **tracklist** now uses the UI
  (proportional) font with tighter rows, so long track/artist names that the
  monospace clipped ("West Coast Connection", …) now fit. The **search box** uses
  the UI font too (the monospace looked out of place; the RENAMER mask keeps it).
  **Grid tiles** no longer carry the media badge — as an overlay on the full-bleed
  cover it read like the artwork was clipped; disc count and format are already on
  the tile's text lines. (The badge stays on List cards.)

- Restructured the List-view release card into four clear lines (#98): line 1 is
  the catalogue number and track/disc count, line 2 the album artist, line 3 the
  album title, line 4 the rest (country · year · format). Previously the artist
  and title shared one line and the count sat in a separate footer row.

- **Media-type badge on the release cover** (#98, Design pass). A small corner
  badge on the 56px cover shows the medium inferred from the release `format`
  (vinyl / CD / digital / generic glyph) and, for multi-disc sets, the disc
  count (`×2`). It stays legible over both the artwork and the striped
  placeholder. The media glyph shows immediately; the disc count fills in once
  the release is fetched. Applies to both List cards and Grid tiles.

- **Bundled monospace font moved out of the CSS into `assets/tagrex-mono.woff2`**
  (a local bundled asset) instead of a ~33 KB base64 data-URI, shrinking
  `style.css` by a third. The font is still fully offline — no external request.

### Added

- **Regex filtering, scoped queries, and saved presets** (#44). The Files filter
  box gains two in-box toggles: **`.*`** for regular-expression matching and
  **`Aa`** for case sensitivity. A regex is compiled as you type, inside a guard,
  so an invalid pattern just reddens the box (the match is suppressed) instead of
  hanging or emptying the table. A **`field:query`** prefix scopes the search to
  one column — e.g. `artist:aphex`, `title:remix`, `position:B1` — while a bare
  query still searches the file name and every tag value. A new **Presets** popover
  saves the whole view — filter text + both flags, the sort column/direction, and
  the grouping — under a name and re-applies it in one click; presets persist
  across sessions (localStorage).

- **Clear all tags for a fresh start** (#94). A **Clear tags** button in the
  TAGGER → EDITOR panel wipes every text tag from the selected files in one
  step, through the normal preview → apply → **undo** path, so it's reviewable
  and reversible. Only the text metadata TagRex models is cleared — the embedded
  cover and the non-text binary frames the write pipeline preserves (DJ cue
  points/loops, ReplayGain, ratings) are deliberately kept, so it's safe on a DJ
  library. To also drop the cover, use the cover well's Remove.

- **Filter release search by media type** (#103). A selector by the search box
  narrows results to **CD / Vinyl / LP / File** (or All). It maps to the Discogs
  `format` search parameter; MusicBrainz folds it into its `format:` query
  (`File` → `Digital Media`, `LP` → `Vinyl`). Changing it re-runs the search.

- **Media type + vinyl position view.** Release import now writes the **media
  type** (`Vinyl` / `CD` / `Cassette` / `File`) to the standard media tag (ID3v2
  `TMED`, Vorbis `MEDIA`), and there's a **Media** column and a `%media%` rename
  placeholder. Building on the vinyl side→disc mapping, a new **`%side%`** rename
  placeholder renders the disc as a side letter on vinyl/cassette (blank on other
  media), so `%side%%track:1% - %title%` names files `A1 - …` on vinyl and
  `1 - …` on CD from one mask. A derived, read-only **Position** column (toggle it
  in the Columns picker) shows the reconstructed `A1`/`B1` notation; the tags
  themselves stay plain integers.

- **Number tracks** (Generator panel). Fills the track number across the selected
  files in table order without going through a provider import: a start value, an
  optional track total and disc number, and an optional **restart per group**
  when a grouping is active. Existing non-numeric positions (vinyl sides like
  `A1`/`B2`) are left untouched rather than flattened. Staged into the
  pending-edits buffer, so it previews and applies through the usual apply/undo
  path. (Track numbers are stored as plain integers — zero-padding is a file-name
  concern, handled by the RENAMER mask `%track:2%`.)

- **Vinyl sides → disc.** A vinyl-side position (`A1`, a bare side `B`, or the
  reverse `1A`) can't keep its side letter in the integer track-number tag, so
  the side now maps to a **disc number** instead: side A → disc 1, B → disc 2, …
  and the track number restarts per side (`A1 A2 … B` → disc 1 tracks 1,2,… then
  disc 2 track 1). On **release import** an optional "Vinyl side → disc" toggle
  applies this — overwriting a file's default `disc 1` so side B really becomes
  disc 2; a **"Split side → disc"** action in the Generator does the same for
  files already tagged `A1`/`B2` by another tool.

- **Leaner file table.** The per-row Play button column is gone: play a track by
  **double-clicking its file name**, or press the **Play button in the bottom
  bar** to start the current row (the last-clicked / selected one, else the top)
  and auto-advance down the list to the end. The selection-checkbox column is now
  **optional** (Settings › Display, off by default) — rows select on click, with
  Cmd/Shift-click for a range or to toggle — so the file name leads the table.

- **Display preferences** (Settings › Display): a **theme selector**
  (Auto / Light / Dark — Auto follows the system appearance and switches live
  when it changes; Light/Dark force one); an optional **condensed table font**
  (a narrower sans so more of each value fits before it truncates; uses a system
  condensed face until a bundled subset is added); and an **adjustable table font
  size** (10–20px, applied live to whichever face is active). Selected table rows
  also use a stronger tint so the selection is legible on a dense dark table.

- Import now also writes the **total track count** (so a file's track reads as
  `N/total`), the **release country** (to a portable `RELEASECOUNTRY` tag —
  `TXXX:RELEASECOUNTRY` on MP3, the same key in Vorbis/APE — with the full
  country name, e.g. `Belgium`), and the **release webpage URL** (to the ID3v2
  `WOAF` URL frame, so players treat it as a real link, not plain text).

- A new **URL** tag field (backed by the `WOAF` frame). The tag reader/writer
  now handles URL-link frames (stored as a URL locator, not text) rather than
  dropping them, and `%url%` is available as a mask placeholder.

- **Catalogue number** is now surfaced in the UI — a "Catalogue #" column (hidden
  by default, toggle it in the Columns popover) and an editable field in the tag
  editor. The value was already written to the CatalogNumber tag on import; it
  just had nowhere to show before.

- An **Album** option in the search-query presets — fills the search box from the
  selected track's album tag.

- **Reset to default** on the reorderable lists (#91). The **Columns** popover
  has a "Reset to default" footer that restores the default set, order,
  visibility, and widths (File · Artist · Title · Album · Year); **Settings ›
  Read priority** has a "Reset" that restores ID3v2 · Vorbis · APE (applied on
  Save, like the rest of the panel).

- Paged release search with **Load more** and **Stop** (#95, #96). Online search
  now fetches results a page at a time (choose 5/10/15 with the **Show** control)
  instead of a whole page at once, cutting traffic to the provider. A **Load more
  results** button pulls the next batch and appends it; a **Stop** button cancels
  the in-progress background loading once the wanted release is already visible,
  keeping what's shown. Works for both Discogs (`page`/`per_page`) and MusicBrainz
  (`limit`/`offset`).

- Build the search query from a preset, not just manual typing (#97). A selector
  next to the search box fills it from the current selection — **Folder name**,
  **File name** (without extension), or **Artist + Title** — and runs the search;
  typing switches it back to **Manual**.

- Release builds for **x86-64** as well as ARM64. The release workflow builds the
  desktop app on native runners: macOS on Apple Silicon (ARM64), and Windows and
  Linux on both ARM64 and x86-64 — five bundles, each on its own runner since
  Tauri can't be cross-compiled between platforms. (macOS Intel is intentionally
  omitted.)

- Write the label and catalogue number on import (#90). Importing a release now
  fills the **Publisher** (label) and **CatalogNumber** tags — previously the
  catalogue number was shown on the card but never written. A release can list
  several label/catalogue-number pairs (even from one label, e.g. La Bush has
  *AS 5606* and *7243 8 52174 2 5*); when there's more than one, the release card
  shows a small **picker** to choose the single pair to write (default: the
  first). Never concatenated, never put in ISRC. Both Discogs (`labels`) and
  MusicBrainz (`label-info`) supply the pairs.

- Find duplicate tracks (#40). A new read-only **Duplicates** view scans the
  open library and groups likely copies by a chosen criterion — artist+title,
  album+track (both normalized for case/whitespace), identical duration, file
  size, or identical bytes — showing each group with the columns to tell copies
  apart (file, artist/title/album, length, size, bitrate). Detection never
  modifies or deletes anything; any cleanup stays an explicit, separate action.

- Cover art: resize before embedding, and use an external cover file (#41).
  **Resize** — Settings › Cover art adds a max dimension (0 = off) and JPEG
  quality; a larger fetched or chosen cover is downscaled to fit and re-encoded
  as JPEG once, up front, before it reaches the embed path, so it doesn't
  inflate every file. **External cover** — a `cover.jpg` / `folder.jpg` (also
  `.jpeg` / `.png`, and `front.*`) sitting next to the tracks is offered as a
  one-click "Use folder image" in the cover well — the inverse of the sidecar
  export. Both flow through the existing preview/apply/undo path.

- ISRC as an exact match key (#54). When a local file and a provider track carry
  the same ISRC (the per-recording code, ID3 `TSRC`), auto-match treats it as a
  definitive hit — short-circuiting the fuzzy title/artist/duration comparison
  entirely, even when the titles differ — and the match summary calls out how
  many were matched "exact by ISRC". MusicBrainz now fetches per-recording ISRCs
  (`inc=isrcs`) and import writes the ISRC onto files missing one; Discogs
  doesn't expose ISRCs. (ISRC identifies a recording, not a pressing.)

- Camelot / Open Key musical-key notation (#55). GENERATOR gains a **Key
  notation** rule that converts the musical key between Camelot (8A, 5B — what
  harmonic mixing uses), Open Key (1m, 1d), and compact musical (Am, F#) — scope
  it to the new **Key** field to convert a whole set. The converter understands
  sharps/flats (incl. ♯/♭), mode spellings (`m`/`min`/`minor`/`-`, bare or
  `maj`), and already-wheel input, and leaves anything it doesn't recognize
  untouched. (BPM and Key are already modeled tag fields, read/write/sortable as
  columns; this adds the notation conversion. Detecting key/BPM from audio stays
  out of scope.)

- Group the table by release id (#87, finishing the deferred bullet of #20).
  Importing a release now writes its provider id to an album-level tag —
  `MUSICBRAINZ_ALBUMID` for MusicBrainz, `DISCOGS_RELEASE_ID` for Discogs (a
  custom field, so it round-trips as a TXXX frame / Vorbis comment on every
  format) — and the previously-disabled **Group › Release id** option is now
  enabled. Rows cluster by whichever id is present (MusicBrainz UUID first, then
  Discogs integer; they don't collide), with a short `Release <id>…` header.
  Grouping stays a view concern — file order is unchanged.

- MusicBrainz as a second metadata source (#33). TAGGER › ONLINE gains a working
  **Source** dropdown (Discogs / MusicBrainz); MusicBrainz needs no token. A new
  `tagrex-providers-musicbrainz` crate implements the `MetadataProvider`
  boundary with blocking HTTP, a required descriptive User-Agent, and pure,
  fixture-tested response mapping; a free-text search uses MusicBrainz `dismax`
  so a plain "artist album" query matches across fields. Front cover art comes
  from the Cover Art Archive (`coverartarchive.org/release/<mbid>/front`) through
  the existing fetch-and-embed path, and the community genre tags feed the genre
  tag (MusicBrainz has no Discogs-style styles). Requests are spaced to
  MusicBrainz's ~1 req/s etiquette and a 503 is surfaced as rate-limited. The
  candidate list and track-mapping flow are unchanged. (The three provider
  commands are now source-parameterized: `provider_search` /
  `provider_fetch_release` / `provider_fetch_image`.)

- Tag-read priority (#84). Settings › Tag defaults gains a drag-to-reorder
  **Read priority** list (ID3v2 / Vorbis Comments / APE). When a file carries
  more than one tag block, values are read from the highest listed block that is
  present, instead of the tag backend's fixed primary-tag order; a prioritized
  block that isn't present is skipped, falling back to what's there. The order
  persists in `settings.json` and applies on the next library open. Most files
  carry a single block, so the default order is almost always transparent.

- Inline-edit validation in the file table (#76). Editing a typed column
  (year / track / disc / bpm) now validates live with the same rule the EDITOR
  form and backend use: an invalid value lights up the cell's danger-red error
  state, is never staged, and keeps "Preview edits" disabled, so an apply can't
  try to write it. Fixing the value clears the error and stages it as normal.
  (Wires the previously latent `td.error` main-table cell state.)

- Resizable table columns (#76). Every column header has a drag grip on its
  right edge; dragging sets an exact pixel width (the table scrolls horizontally
  when the columns exceed the pane and fills it when they don't), and a
  double-click on the grip resets that column to its default. Widths persist
  across sessions (localStorage) and are keyed by column, so they follow the
  configurable column set (#43). Header clicks still sort; grip drags never do.

- Bundled disambiguating monospace (#76). JetBrains Mono Regular (Apache-2.0),
  subset to Latin + Cyrillic + punctuation and embedded as a data-URI woff2, now
  backs the file table, mask inputs, catalogue numbers and the release
  tracklist. It distinguishes 0/O/o and 1/l/I/i at 11px, covers Cyrillic tags,
  and has its code ligatures stripped so file names never fuse (e.g. "->" stays
  two glyphs). The system mono stack remains the fallback for uncovered glyphs.

- User-configurable table columns (#43). A "Columns" popover in the table
  toolbar lets you show/hide any modeled tag field and drag to reorder them; the
  File column stays pinned first. The header and rows are built from the chosen
  set, inline editing and per-column sorting work for whatever is shown, the
  filter searches every visible field, and the choice persists across sessions
  (localStorage). (Grouping keeps its existing folder/artist/album options.)

- GENERATOR and EXPORTER panels redesigned (Claude Design pass) — the last two
  plain mode panels. **GENERATOR**: the flat rule table becomes drag-reorderable
  rule cards, each a step number + kind + a per-kind body (find/replace with its
  flags, change-case as a segmented control, remove-diacritics header-only).
  Dragging the grip reorders the chain (with a drop indicator and a lifted-card
  state); ↑/↓ stay as the keyboard/fallback. A live empty state keeps the scope
  selector and Add-rule row actionable. **EXPORTER**: Format is now a segmented
  control (Playlist / CSV / Report) with a single hint that swaps per format, a
  Mask row that reveals only for the report format, aligned rows, and a calm
  read-only note.

- A Settings screen (#79, Claude Design pass). A top-bar gear (with a dot when a
  Discogs token is set) opens a right-edge slide-over over a scrim — app-wide
  preferences, deliberately outside the per-mode panel flow. **Discogs**: the
  personal token, promoted here out of the gear behind TAGGER › ONLINE.
  **Network**: an HTTP/SOCKS proxy for Discogs requests, and a client-side rate
  limit (requests/min, 0 = off; the server's 429/Retry-After is honoured either
  way). **Tag defaults**: the ID3v2 version to write (v2.3 or v2.4). Settings
  persist to a `settings.json` in the app config dir and apply immediately.
  (Cover size/quality is deferred to the cover-resize work #41; tag-read
  priority to a later pass.)

- TAGGER › EDITOR redesigned (Claude Design pass). The flat label/input table
  becomes a grouped, scannable form: a **Core** group (Artist, Title, Album,
  Album Artist, Track, Track Total, Disc, Year, Genre) always open and a
  collapsible **Extended** group (Comment, Composer, Publisher, BPM, ISRC, Key,
  custom fields). Typed fields now validate **as you type** — a bad Year, Track,
  Disc, Track Total, or BPM shows an inline error (red row + "✕ 4-digit year" /
  "numbers only" hint) mirroring the backend rule, instead of only being caught
  at apply; numeric fields render as narrow right-aligned figures. The three
  row states — dirty (unsaved), multiple-values (differs across the selection),
  and error — are visually distinct via a left marker, tint, and label
  treatment.

- EDITOR cover art is now a **cover well** instead of two bare buttons. It shows
  the selection's front cover as a thumbnail with three states — one shared
  cover, no cover (the inert-stripe placeholder), or mixed (a small fan of the
  differing covers, "N/M with a cover") — and offers Replace / Remove / Export
  inline. Dragging an image onto the well embeds it (with a drop-target state);
  the whole well is the click/drop target when there's no cover. Remove routes
  through the normal preview/apply/undo path. Backed by two new commands,
  `read_cover_summary` and `preview_cover_remove`.

- Per-field "don't-be-a-fool" validation in the preview. Beyond the year (which
  must be a valid 4-digit timestamp or it corrupts the file), the track, disc,
  and track-total fields now require a plain integer and BPM requires a number
  (integer or decimal), because the tag writer silently drops a non-numeric
  value for those frames. Free-text fields (artist, title, album, genre,
  comment, ISRC, key, catalog number, …) still accept anything. A rejected value
  shows as an error cell in the diff and is skipped on apply. The rule lives in
  the tag engine (`is_writable_value`) so the preview flags exactly what the
  writer would mishandle.

### Added

- Preview rows can be individually excluded from an apply (#81). The change-plan
  diff has a leading checkbox column again (all ticked by default); unticking a
  row drops it from what a single Apply writes and journals, and the header
  checkbox toggles all with an indeterminate state. Excluded tag-edit rows keep
  their staged edits for a later apply.

### Fixed

- A file whose tags can't be parsed is now listed instead of vanishing (#83).
  `list_tracks` used to silently drop any file it couldn't read, so a single
  malformed frame made a track disappear from the library (looking like data
  loss though the file was intact). Such a file now shows as an inert, greyed,
  non-selectable placeholder ("couldn't read tags — file left untouched") that
  still counts in the total; it's kept out of the default selection and every
  mode's preview skips it.

- Auto-match mis-aligned files when some didn't match, which would write wrong
  tags on import. Matched files were packed densely by their matched position,
  so any unmatched file left a gap that shifted every file after it by one —
  and since import maps release track `i` onto file `i` by position, the shifted
  files got another track's title/artist/number. Each matched file is now placed
  at the position of the track it matched, and unmatched files fill the remaining
  slots without displacing the matched ones.

- A short numeric year could corrupt a file and make it vanish from the library.
  The year is written as a timestamp that must be exactly 4 digits; a shorter
  numeric value like `222` was accepted on write but rejected by the tag reader,
  after which the whole file failed to read and was silently dropped from the
  track list (looking like data loss, though the file was intact on disk). The
  year validation now requires exactly 4 digits (matching the tag backend) at
  the preview layer, and `TagEngine::write` guards the year before touching the
  file, so no plan source (edits, transforms, import) can corrupt one — a
  rejected value leaves the file untouched.

### Added

- Preview rejects an invalid tag value instead of writing it (#82). A change
  plan now validates each proposed value and flags a rejected one; the preview
  marks that cell as an error (the state styled in #80/#76) while apply skips it,
  so the field keeps its current on-disk value. The first validated field is the
  year: a non-numeric or implausible year (e.g. `19x6`) is rejected, while a
  plain year or a dated `1996-05-01` passes. The flag rides on the plan DTO
  (`#[serde(default)]`, so older plans still deserialize) and is set at every
  plan source — tag edits, transforms, and Discogs import.

- Preview shown as a table-diff (#80). The staged change plan is no longer a
  vertical `Current → New` list but a table that mirrors the main file table, so
  a batch is scanned in the same layout the user reads it in. The core columns
  (File · Artist · Title · Album · Year) always show; one extra column is added
  per changed non-main field (Album Artist, Track, Genre, …) with an
  accent-underlined header, and a Cover column appears when a cover changes.
  Cells show the new value; unchanged cells are dimmed so changes pop, a folder
  move adds the new path line on the File cell (#37), and the File column stays
  pinned on horizontal scroll. The old value is on hover, or revealed
  struck-through under every changed cell via a "Show old values" toggle. Error
  (rejected value) styling is wired but latent until the backend flags a change
  invalid. (The design's per-row "include in this apply" checkbox is deferred
  until the apply path supports a partial plan.)

- Keyboard row navigation in the file table (#76). A roving focus moves between
  rows with ↑/↓ (drawing the new focus ring), and Space toggles the focused row's
  selection — so a keyboard-heavy tool's main surface is now operable without the
  mouse, complementing the existing click / ⌘ / Shift selection.

- Rich release picker in TAGGER (#27, step 2 of 2). Discogs search results are
  now expandable cards instead of a flat list: each shows a cover thumbnail
  (fetched in the background), the catalogue number as an accent chip, and
  country · year · format. Clicking a card lazily fetches the release and reveals
  its tracklist inline (checkbox · number · title · artist · duration) with a
  live selected count; Enable/Disable all, Auto-match, Embed cover and Import are
  all per-card. A List/Grid toggle switches to compact cover tiles. Backend: the
  Discogs search DTO now carries `thumb_url`, `country`, `label`, `format` and
  `catalog_number`. Nothing is written until Import goes through the usual
  preview/apply/undo path. (The match-confidence bar from the design is deferred
  until candidates are scored against the selection.)

- Native folder picker (#74). A "Browse…" button next to the library path opens
  the OS folder chooser and loads the picked folder (the scanner already
  recurses into its subfolders), so opening a library no longer means pasting a
  path. Built on `tauri-plugin-dialog`; outside the desktop shell it falls back
  to focusing the path field.

- Text transformations (#34): a "Transform…" dialog runs an ordered chain of
  cleanup rules over the selected files' tags or filenames, previewed and applied
  through the normal journaled path. Rules are find-and-replace (literal or
  regex, with whole-word and case-sensitivity switches), change case (lower,
  UPPER, Title, Sentence — with a data-driven exception list that keeps acronyms
  and roman numerals like `DJ` and `III` from being mangled), and remove
  diacritics (`Björk` → `Bjork`, expanding ligatures and `ß`). Rules can be
  reordered and scoped to all tags, one field, or the file name. A malformed
  rule (bad regex, unknown kind) is reported rather than silently doing nothing.

- Conditional sections in masks (#68). `[...]` renders only when a placeholder
  inside it resolved to something and is dropped whole otherwise, so one mask
  serves a library where some albums have a year and some don't:
  `[%albumartist%] - %album%[ (%year%)]/%disc%%track% [%artist% - ]%title%`.
  Sections nest, a missing tag inside one merely suppresses it (outside one it
  is still an error), and `'x'` quotes a literal `%`, `[` or `]`. In the extract
  direction a section becomes an optional group.
- `%catalognumber%` joins the addressable fields, mapped to the catalogue-number
  tag — it appears in real rename patterns and is Discogs' most precise key.

- Track numbers zero-pad to two digits when rendered from a mask (#65), so a
  plain alphabetical sort stays correct and a concatenated `%disc%%track%` reads
  as `101` (disc 1, track 01) rather than `11`, which a player would take for
  track eleven. Any placeholder can set its own width — `%disc:2%`, or
  `%track:1%` to opt out. Values that aren't purely numeric (`A1`, `1/12`) are
  left alone.
- Reorganize files into folders from a template (#37): a "Reorganize…" action
  renders a full relative path from a mask (`%albumartist%/%year% - %album%/
  %track% - %title%`), previews the moves, and applies them through the same
  journaled pipeline as a rename. Missing folders are created, and undo removes
  exactly the folders the batch created — a directory that already existed is
  never deleted, even if the rollback leaves it empty. Only literal slashes in
  the pattern create folders; tag values still have their separators stripped,
  and a pattern that would produce an empty component or climb out of the
  library is refused.
- Extended tag-field editor (#35): a "Fields…" dialog edits every field the
  model knows for the whole selection — album artist, track/disc numbers and
  totals, genre, comment, plus new first-class Composer, Publisher, BPM, ISRC
  and Key fields — and can add arbitrary custom fields. A field whose value
  differs across the selection shows `<multiple values>` and is left untouched
  unless typed into, so editing one field can't silently flatten the rest.
  Changes land in the same pending-edits buffer as inline table edits, and the
  new fields are usable as rename-mask placeholders (%composer%, %bpm%, …).
- Support every container the tag backend handles (#36): AAC, AIFF, WAV, Opus,
  Speex, Musepack, Monkey's Audio and WavPack alongside the original MP3/FLAC/
  OGG/M4A. These files were previously skipped by the scanner even though the
  preview player already decoded them. AIFF, WAV and AAC store their tags in
  ID3v2, so they now take the same concrete-tag write path as MP3 — otherwise
  adding them would have risked exactly the frame loss fixed in #52, and AIFF/WAV
  are where DJ software keeps cue points.
- Use track lengths as a matching signal (#64). Release track durations are now
  parsed and shown in the release view, and folded into the match score:
  agreement confirms, a large gap lowers confidence and is reported as a delta,
  but length never rejects a candidate on its own — provider durations are
  hand-transcribed and disagree with real files too often to be trusted that
  far. Adds order-preserving alignment by duration sequence for the case that
  matters most: a folder of `track01.mp3`-style files with no usable titles,
  where the ordered vector of lengths identifies the release on its own.
- Match provider candidates by content instead of result order (#53). A new
  matching module normalizes titles progressively (case, throwaway attributes
  like "Original Mix", punctuation, leading articles), takes an exact hit at any
  level, and otherwise falls back to a normalized Levenshtein similarity gated
  by a strictness threshold, with optional artist and duration checks. Remix
  credits are never stripped — a remix is a different recording. Discogs search
  results are now ranked by real similarity to the query rather than the order
  the API returned them, and an "Auto-match" action in the release view reorders
  the selected files to line up with the tracklist by title, so an import can no
  longer tag a whole album one title out of step.
- Exporters (#19): an "Export…" action writes the selected tracks into the
  opened library as an extended M3U playlist (relative entry paths and real
  track lengths), a CSV of the tag columns (RFC 4180 quoting), or a text report
  rendered from a mask template using the same placeholders as rename masks.
  Read-only — the audio files are never modified. Export file names must be bare
  names, so an export can't be steered outside the library.
- Expand All / Collapse All for groups (#32): buttons next to the Group selector
  (shown only while grouped) toggle every group at once, reusing the in-place
  collapse path so selection and in-progress edits survive.
- Group the track table (#20): a "Group" selector groups rows by folder, artist,
  or album under collapsible headers showing each group's track count; clicking a
  header collapses/expands it without a re-render, so selection and in-progress
  edits survive. Grouping is strictly a view concern — it never reorders the
  underlying track list, and position-based mapping (rename masks, Discogs
  import) now explicitly follows that list rather than the visual row order.
  Grouping by release id is listed but disabled until a release identifier is
  stored on tracks.
- Gapless playback (#30): the preview player now runs on a native rodio/
  Symphonia backend instead of a WebView `<audio>` element. A dedicated audio
  thread keeps the current and next track queued in one sink, so tracks play
  back-to-back with no gap — seamless on continuous/mixed compilations. As a
  bonus it decodes every format we handle, including OGG (which the old WebView
  player couldn't play). The UI drives it via `player_*` commands and polls a
  status snapshot for the seek bar / time; auto-advance (#29) is now realized by
  the backend queue. CI installs `libasound2-dev` (ALSA) for the Linux build.
- Player auto-advance (#29): when a track finishes, the player automatically
  plays the next visible track (respecting the current sort/filter/manual
  order), continuing down the list until it ends or the user stops. An
  unplayable file (e.g. an unsupported format) is skipped mid-run rather than
  halting playback; a manually chosen unplayable file just reports and stops.
- Always-visible player controls (#31): the player bar stays docked once a
  library is open, showing a disabled idle state ("No track loaded", `0:00 /
  0:00`) instead of appearing only during playback and vanishing on stop.
- Built-in preview player (#28): a ▶ button on each track row auditions the
  file in an in-app player bar (play/pause, stop, seek, elapsed/total time) — no
  external player, no leaving the app. The backend streams the file's bytes to
  the webview as a Blob, which plays the formats WKWebView supports (MP3, M4A,
  FLAC); unsupported files (e.g. OGG) surface a friendly message instead of
  failing silently. Preview-only: reads bytes, never touches the tag pipeline.
- Genre tag from Discogs Style, not Genre (#26): a Discogs import now fills the
  genre tag from the release's `styles` (e.g. `Trance/Tribal/Techno`) rather
  than the coarse `genres` (e.g. `Electronic`), which is closer to what a genre
  tag usually means. Multiple styles are joined with `/` (matching the common
  library convention); releases with no styles fall back to their genres. The
  provider now exposes `genres` and `styles` separately instead of merging them.
- Export embedded cover art to disk (#25): an "Export cover" toolbar action
  saves the embedded front cover of the selected files as a `cover.<ext>`
  sidecar next to each one (extension from the cover's MIME type). Read-only for
  the audio files — it never touches the tag-write/undo path. Tracks sharing a
  folder collapse to a single `cover.jpg` (one write, not one per track), and
  files without an embedded cover are reported as skipped rather than failing.
- Fetch cover art from Discogs (#24): the release detail view now shows the
  release's primary image (downloaded through the backend, since Discogs image
  URLs need the token + User-Agent the webview can't send) with an "Embed
  cover" action that embeds it into the selected files. The fetched bytes reuse
  the same preview/apply/undo cover path as a locally chosen image.
- Cover art embed (#18, core): embed a front cover from a local image file
  into the selected tracks, previewed with a thumbnail and applied through the
  same journaled/undoable path as tags (a new cover change kind in the plan,
  executor, and SQLite journal — undo restores the previous cover). Fetching
  covers from Discogs (#24) and exporting them (#25) are tracked separately.

### Changed

- Reorganized the TAGGER panel into ONLINE / EDITOR sub-tabs (#77). Online Discogs
  search and the release cards live under **ONLINE** with a pinned search header —
  only the results scroll now, not the whole panel; hand-editing tag fields and
  cover art live under **EDITOR**. The Discogs token moved out of the way behind a
  gear toggle (a proper Settings area is still to come) and is remembered as
  before.

- Typography scale and tabular numerals (#76). The ad-hoc font sizes, weights and
  letter-spacings across the UI now reference the design-system type tokens
  (`--text-*`, `--fw-*`, `--ls-*`), tidying the scale without changing how it
  looks. Figures that stack or are compared column-to-column — years, durations,
  track/disc counts, the selection count, player time — now use `tabular-nums`
  so their digits line up. (A bundled disambiguating mono is left as a token slot
  for later; the system mono ships today.)

- Table-row state layering (#76). A row can be hover + selected + dirty (per
  cell) + playing + keyboard-focused at once. Backgrounds are now ranked (dirty
  cell → selected row → hover) and the rest move to orthogonal channels that
  never fight the fill: the **playing** track is a left-edge accent bar (it was a
  full-row tint that overwrote the selection tint), and keyboard focus is an
  inset ring. Also adds latent per-cell error styling for a future rejected-value
  state.

- One "inert / unavailable" visual language (#76). Disabled controls, empty
  states and in-flight loaders now share a single diagonal-stripe motif (the
  release-cover placeholder, generalized): disabled buttons/fields get soft
  stripes under a muted label instead of a flat `opacity` fade, empty states are
  dashed striped panels, and a release's tracklist shows a shimmering skeleton
  while it fetches.

- Visible keyboard focus rings, and the design-system token layer they sit on
  (#76). Every control now shows a two-layer accent focus ring on keyboard
  navigation (`:focus-visible`, so plain mouse clicks stay quiet) — the app is
  keyboard-heavy but previously showed no focus at all. This also lands the
  foundation tokens from the Claude Design pass (type scale, line-heights,
  weights, spacing scale, radii, the focus-ring, the inert-stripe motif, and
  selection/dirty/error tints) that the rest of the states/inert/typography
  integration will build on.

- Split the accent into fill vs ink for text contrast (#76). A new `--accent-ink`
  token carries the accent where it is used as *text* (active tabs, brand mark,
  sort indicator, rule numbers), separate from `--accent` used as a *fill* behind
  white text (buttons, selection, tab underline). This lets the accent-as-text
  clear small-text contrast independently of the fill — the win is in dark mode,
  where the fill green as small text was borderline.

- Reworked the main layout around mode tabs and a persistent file table (#27,
  step 1 of 2). The pile of toolbar buttons that each opened a modal is gone;
  instead the file table is the permanent subject and four mode tabs —
  **RENAMER** (rename mask + reorganize), **TAGGER** (Discogs online + field
  editor + cover), **GENERATOR** (transform/cleanup), **EXPORTER** — swap only a
  right-hand panel. The panel collapses and its divider drags, so the table can
  take the full width. A Files/Preview tab over the table shows every mode's
  change plan in one place (Apply/Discard), and a status line tracks the
  selection count. Selection is now a first-class set that survives re-renders
  (sort, reorder, auto-match, staging edits) instead of living in the DOM and
  being silently reset to "all": click selects a row, ⌘/Ctrl toggles, Shift
  ranges, and double-clicking a group's name toggles that whole group (its caret
  collapses it). Cells edit on double-click; the TAGGER field grid follows the
  current selection. The accent is now the brand green with a dedicated red kept
  for danger (errors, deletions, the "old" side of a diff); the table is a
  compact monospace. Step 2 (a richer release picker with cover thumbnails) is
  tracked on #27. Design follow-ups (colour shades, resizable columns) are on
  #76.

### Fixed

- Undo is scoped to the currently open library (#75). The undo journal is shared
  across every library you open, so after working in one library and opening
  another, the second library's Undo offered the first's batches — and undoing
  one then failed with "path resolves outside the allowed root", stranding it.
  History now lists only batches whose files sit under the open library (matched
  against both the raw and canonicalized root), so Undo always applies to what
  you are actually looking at.

- Discogs disambiguation suffixes are stripped from every artist in a credit,
  not only the last one (#69). Discogs tags each artist individually, so a
  joined credit carries them mid-string — `Zolex (2), Carat Trax (3)`,
  `Oxygen (9) feat. Nbg (2)` — and only the trailing one was removed. Search
  results were worse off: they arrive as one combined "Artist - Title" string
  and were not cleaned at all, so every suffix survived into the candidate list.
  A suffix is now removed wherever it is followed by a name boundary, which
  keeps genuine parentheticals like `Godspeed You! Black Emperor (F#A#)` and
  `Apollo (440) Sound` intact.

- Folder masks respect the platform separator (#71). Only `/` counted as a
  directory boundary, so a pattern written with `\` — the natural form on
  Windows, and what an imported configuration carries — was not recognised as
  having folders at all: the `..` and empty-component guards never saw the
  components, and on macOS the backslash ended up as a literal character inside
  one long file name. Silently doing the wrong thing rather than failing. Both
  separators are now accepted in a pattern, and the path is built component by
  component so the platform supplies its own separator. Tag values keep having
  both stripped, so a value still cannot inject a directory.

- Masks accept two placeholders in a row (#65). `%disc%%track%` was rejected as
  ambiguous at parse time, which also blocked rendering — but only *extraction*
  is ambiguous there, since nothing says where one value ends and the next
  begins. The check moved to `extract`, so such a pattern now renders fine and
  only refuses the filename-to-tags direction.

- Tag writes no longer destroy frames the tag model can't express (#52).
  `TagMap` is text-only, so rebuilding a tag from it wiped everything else on
  every edit, import or rename — DJ cue points and loops, ratings, ReplayGain
  and other private/binary frames. MP3 is now written through its concrete
  ID3v2 tag, because lofty's generic tag doesn't even surface those frames when
  reading, so an MP3 round-tripped through it lost them silently; non-text
  frames are carried over while text frames come from the model, so clearing a
  field still clears it. Cover embed/remove take the same path. Other formats
  keep the generic tag but now start from the file's existing one, not a blank.
- Tag writes no longer strip embedded artwork: `TagEngine::write` rebuilt the
  tag from the text fields only, so any edit/import/rename silently dropped the
  cover. It now carries existing pictures over.

- Sort the track table by column (#21): click a header (File/Artist/Title/
  Album/Year) to sort, click again to reverse; an arrow marks the active
  column. Sorting reorders the underlying list so position-based mapping
  (rename masks, Discogs import) follows the visible order; a manual
  drag-reorder supersedes the column sort.
- Filter the track table (#22): a search box hides rows that don't match a
  substring across the filename and tag columns; the count shows shown/total.
  Filtering is view-only — selection and mapping operate on the visible rows.

- Unified pending-edits model (#23): inline cell edits and Discogs import now
  feed one buffer, so they compose into a single preview and Apply instead of
  two disconnected flows. Import merges into pending edits without overwriting
  a field the user already edited by hand (manual wins), edited/imported
  values both show as dirty cells, and pending tag edits survive a rename
  (remapped to the new paths) rather than being silently lost.

- Discogs release import in the GUI (#10): a Discogs panel (token + search →
  candidate list → release tracklist) imports metadata onto the selected
  files, previewed and applied through the same journaled/undoable path.
  Following the established batch-tagger model, the user resolves the mapping
  explicitly:
  each release track has a checkbox (with Enable/Disable all), and files can
  be drag-reordered in the main table so they line up. Enabled tracks map onto
  the selected files in order; the track number comes from the release track's
  own position (so an aligned file keeps its real number), and files with no
  matching track get only album-level fields. `App::preview_import` builds the
  plan from the user's resolved selection.

### Fixed

- Discogs import no longer scrambles tags: the previous version mapped release
  tracks onto files by scan order (unrelated to the tracklist), silently
  writing wrong artist/title/track to a partial selection. Import is now
  user-resolved (see above), and the track number is never invented from the
  selection index.
- Inline tag editing in the GUI (#9): artist/title/album/year cells in the
  track table are editable; edited cells are highlighted, "Preview edits"
  shows a field-level current→new diff, and Apply writes through the same
  transactional path as renames (so tag edits are journaled and undoable).
  Backed by `App::preview_tag_edits`, which reads each file's current value as
  the change's `old` and drops no-op edits.

- Workspace skeleton: `tagrex-core` (tag model, mask engine, transform
  pipeline, transaction pipeline, undo journal — all module signatures in
  place, `TagEngine` I/O still `todo!()`), `tagrex-providers-discogs`
  (provider trait implementation, HTTP client still `todo!()`), and a
  placeholder `app` binary proving the workspace links.
- CI on GitHub Actions: `cargo fmt --check`, `clippy -D warnings`, `build`,
  `test`.
- Tracking issues for the remaining implementation order from
  `docs/architecture.md` (#1-#7).
- `TagEngine::read`/`write` wired up to `lofty` (#1): the ten first-class
  `TagField`s map to `lofty` `ItemKey`s in both directions, `Custom` fields
  round-trip through `ItemKey::Unknown`.
- `read_tags` example (`cargo run -p tagrex-core --example read_tags --
  <path>`): read-only manual check of what `TagEngine` sees in a real file,
  no GUI required.
- Directory scanner (#2): `scan` walks a tree with `walkdir` and lazily
  yields supported audio files instead of collecting them up front, per the
  50k+ files requirement in `docs/architecture.md`. `scan` example for
  manually checking it against a real library.
- Mask engine (#3): `Mask::parse`/`render`/`extract`. Both directions are
  derived from the same parsed segment list — `render` substitutes it,
  `extract` compiles it into one anchored, escaped regex — so there's no
  second matcher to drift out of sync with `render`. Placeholders are
  limited to the ten first-class `TagField`s for now; `Custom` fields aren't
  addressable from a mask yet.
- Transaction pipeline (#4): `Executor::apply`/`undo` — the only writers in
  the codebase. `apply` takes an `allowed_root` and rejects the whole plan
  (before writing anything) if any path resolves outside it, if the on-disk
  state is stale relative to the plan, or if the plan carries a rename.
  Applied batches are recorded so `undo` can restore each field's previous
  value. `VecJournal`, an in-memory `UndoJournal`, backs the pipeline until
  the persistent SQLite journal (#5) lands. Tag writing and renaming are
  separate operations, each with its own tab as taggers conventionally present
  them; this increment does
  tag writes only, rename tracked separately.
- Persistent SQLite journal (#5): `SqliteJournal` (via `rusqlite`, bundled
  SQLite) durably records batches across three normalized tables so an
  applied batch survives an application restart — the "renamed 8,000 files,
  closed the app, realized the mask was wrong" scenario is now recoverable
  after reopening. Batch ids are assigned by the journal (database
  autoincrement) rather than a process-local counter, so they stay unique
  across restarts.

- Rename execution in `Executor` (#8): a plan's `rename_to` moves are now
  applied (and reversed on undo). Within a file, tags are written before the
  rename so a mid-move failure leaves the file at its old path with new tags;
  undo reverses the move first, then restores tags. The whole plan is
  pre-flighted for rename safety — targets must resolve inside `allowed_root`,
  must not already exist on disk, and two files may not target the same path
  (`PlanError::RenameCollision`). Chained/cyclic renames (a target that is
  another file's source) are conservatively rejected for now.

- Discogs metadata provider (#6): `DiscogsProvider::search`/`fetch_release`
  over a blocking `ureq` client (personal-token auth, required User-Agent).
  429 responses surface as `ProviderError::RateLimited` with the `Retry-After`
  value; auth/not-found/other statuses are mapped too. Discogs' numeric artist
  disambiguation (`Artist (3)`) is stripped through a core transform-pipeline
  step (`StripDiscogsSuffix`). Response mapping is factored into pure functions
  and unit-tested against fixture JSON (no network); a `discogs_search` example
  exercises the live API with a token.

- Application command layer (#7): the `tagrex` crate is a library exposing
  `App` — the thin, GUI-agnostic surface the shell forwards intent to (open
  library, list tracks, preview a mask rename, apply, undo, history, Discogs
  search/fetch). Data crosses the boundary as serde DTOs so `tagrex-core`
  stays serialization-free. The library root doubles as the executor's
  `allowed_root`.
- Tauri 2 desktop shell (#7): the `tagrex` binary is now a Tauri app — a thin
  window whose `#[tauri::command]`s are one-line forwards into `App`, over a
  static HTML/CSS/JS frontend (no npm/JS-framework build step) that renders
  the track table and the current→new rename preview. Verified end to end on
  the real native window: open a folder → preview by mask → apply (real
  renames + a persisted batch in the SQLite journal) → undo (reverted on disk,
  batch cleared). Only the GUI crate needs a modern toolchain (Tauri 2 raises
  the MSRV to 1.82); the core crates stay at 1.75.

### Changed

- `UndoJournal::record` now returns the journal-assigned `BatchId` instead of
  `()`; the journal owns id assignment so ids survive restarts. `TagField`
  gains a lossless `to_storage_key`/`from_storage_key` codec for persistence.

### Fixed

- `TagEngine::read` now also recognizes `RecordingDate` (ID3v2.4 `TDRC`) as
  `TagField::Year`, not just the legacy `Year` (`TYER`). Verified against files
  tagged by the common Windows taggers, which write the year exclusively through
  `RecordingDate` — without this, `Year` was silently empty for most
  real-world files.
