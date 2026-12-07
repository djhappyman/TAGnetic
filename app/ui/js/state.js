// The state every part of the frontend shares (#143 split it out of app.js).
//
// Most of the UI's state belongs to exactly one feature and stays private to
// its module; what lives here is the handful of things several modules read:
// the open library, what is selected, the staged plan, and how the table is
// currently shown.
//
// Reassignable values are exported as live bindings plus a setter. An imported
// binding can be read from anywhere and always shows the current value, but it
// cannot be assigned to from another module — hence `setTracks(...)` rather
// than `tracks = ...`. Values that are only ever mutated in place (the
// selection set, the edit buffer) need no setter and are plain exports.

// The open library's tracks, in mapping order (never reordered by grouping),
// with a path index kept beside them (#184). Nothing should scan the array to
// find one file: on a library of a few thousand, the tag-field grid did exactly
// that once per selected path and again per field, and a single row click cost a
// quarter of a second.
export let tracks = [];
export let contentRevision = 0;
export function invalidateTrackContent() { contentRevision++; }
let trackIndex = new Map();
let trackOrder = new Map();
export function setTracks(value) {
  tracks = value;
  invalidateTrackContent();
  reindexTracks();
}

// Rebuild the index after the list is reordered in place (the drag reorder does
// that) — the entries are the same, but their order is what the table shows.
export function reindexTracks() {
  trackIndex = new Map();
  trackOrder = new Map();
  tracks.forEach((track, index) => {
    trackIndex.set(track.path, track);
    trackOrder.set(track.path, index);
  });
}

// The staged ChangePlan, and what produced it — apply() uses the source to
// decide whether to clear pending tag edits ("edits") or remap them across a
// rename ("rename").
export let previewPlan = null;
export let previewInputPlan = null;
export let sharedStagingEnabled = false;
export function setSharedStagingEnabled(value) { sharedStagingEnabled = value; }
let previewDecorator = null;
let previewPublicationPaused = 0;
let localWorkspaceParked = false;
export function setPreviewDecorator(decorator) { previewDecorator = decorator; }
export function withoutPreviewPublication(work) {
  previewPublicationPaused++;
  try { return work(); } finally { previewPublicationPaused--; }
}
export function resolvedPreviewPlan(plan) { return plan === previewInputPlan ? previewPlan : plan; }
export function setPreviewPlan(value, { touched = [] } = {}) {
  previewInputPlan = value;
  const publish = !previewPublicationPaused && !localWorkspaceParked;
  previewPlan = publish && previewDecorator ? previewDecorator(value, touched) : value;
  if (publish && typeof document !== 'undefined') {
    const event = new CustomEvent('tagrex:manual-plan-changed', { detail: value });
    event.stageTouched = touched;
    document.dispatchEvent(event);
  }
}
// The release cover an import wants written alongside its tags (#207), waiting
// for the staging call that turns the pending edits into a plan. One plan means
// one Apply and one undo for what the user did as a single action; leaving the
// cover to its own batch is what made undoing an import bring back the tags and
// keep the artwork.
export let pendingImportCover = null;
export function setPendingImportCover(value) {
  pendingImportCover = value;
}

export let previewSource = null;
export function setPreviewSource(value) {
  previewSource = value;
}

// While a plan is staged the file table enters a DIFF-STATE in place (#117):
// `diffByPath` maps each changed path to its change so the row renderer can show
// the diff, and `applySelection` is the subset of those paths ticked to apply
// (the sel column's meaning switches from row-selection to apply-scope while
// diffing). Both are null/empty when not diffing.
export let diffByPath = null;
export function setDiffByPath(value) {
  diffByPath = value;
}
export let applySelection = new Set();
export function setApplySelection(value) {
  applySelection = value;
}

// path -> Map(field -> newValue): pending tag changes not yet applied. Both
// inline cell edits and Discogs import feed this one buffer, so they compose
// into a single preview/apply. A value of "" means "clear the field".
export const edits = new Map();

// The set of selected file paths — the single source of truth for what every
// mode operates on. Kept here (not in the DOM) so a re-render (sort, reorder,
// auto-match, staging edits) never silently wipes or widens the selection.
let selectionRevision = 0;
export function selectionVersion() { return selectionRevision; }
class SelectionSet extends Set {
  add(path) { if (!this.has(path)) selectionRevision++; return super.add(path); }
  delete(path) { const removed = super.delete(path); if (removed) selectionRevision++; return removed; }
  clear() { if (this.size) selectionRevision++; super.clear(); }
}
export const selection = new SelectionSet();
let selectedSnapshot = null;

// All async consumers bind both their source data and destination paths to this
// revision. A -> B -> A is still a new subject; a late response cannot revive it.
export function captureSelection() {
  return { paths: selectedPaths(), selectionRevision, contentRevision, library: tracks };
}
export function isSelectionCurrent(subject) {
  return !!subject && subject.selectionRevision === selectionRevision &&
    subject.contentRevision === contentRevision && subject.library === tracks;
}

// Selected paths in `tracks` (mapping) order — NOT the visual/DOM order. This
// keeps position-based mapping (rename masks, Discogs import) tied to the real
// file order even when the view is grouped (#20). Reads the `selection` set, so
// it survives re-renders.
export function selectedPaths() {
  if (selectedSnapshot?.revision === selectionRevision && selectedSnapshot.order === trackOrder) return selectedSnapshot.paths;
  const paths = orderedSelectedPaths();
  selectedSnapshot = { revision: selectionRevision, order: trackOrder, paths };
  return paths;
}
function orderedSelectedPaths() {
  if (selection.size === 0) return [];
  // Row clicks usually select a handful out of a large library. Resolve that
  // small set through the existing path index, retaining mapping order rather
  // than paying for a full-library scan in each selection-dependent panel.
  if (selection.size < tracks.length / 4) {
    return [...selection].filter((path) => trackIndex.has(path))
      .sort((a, b) => trackOrder.get(a) - trackOrder.get(b));
  }
  // A broad range/select-all is already O(library); a linear walk beats sorting.
  const paths = [];
  for (const track of tracks) if (selection.has(track.path)) paths.push(track.path);
  return paths;
}

// The file table's columns are user-configurable (#43): "file" (always first,
// structural) followed by any modeled tag field, in a persisted order.
// Selection and artwork precede that logical list in the DOM. Keep this shared
// offset for row/header spans, grid coordinates and virtual measurement rows.
export const TABLE_DATA_COLUMN_OFFSET = 2;
export const ARTWORK_COLUMN_WIDTH = 24;
// The columns a fresh library starts with (#173). A chosen set is persisted and
// wins over this, so changing it never rearranges anyone's table.
// TagScanner 6.1.21 File view order; Artwork is Tagnetic's fixed indicator.
export const STANDARD_COLUMN_ORDER = [
  "file", "artist", "title", "album", "track", "albumartist", "year", "genre",
  "composer", "disc", "comment", "custom:ORIGARTIST", "custom:TPE4", "custom:CONDUCTOR",
  "custom:LYRICIST", "bpm", "key", "custom:GROUPING", "custom:SUBTITLE", "isrc",
  "publisher", "custom:COPYRIGHT", "url", "custom:ENCODEDBY", "path", "length",
  "size", "bitrate", "channels", "sample_rate", "format", "tagtypes", "modified",
];
const hiddenByDefault = new Set([
  "comment", "custom:ORIGARTIST", "custom:CONDUCTOR", "custom:LYRICIST", "custom:GROUPING",
  "custom:SUBTITLE", "isrc", "publisher", "custom:COPYRIGHT", "url", "custom:ENCODEDBY",
]);
export const DEFAULT_COLUMNS = STANDARD_COLUMN_ORDER.filter(key => !hiddenByDefault.has(key));
export let visibleColumns = DEFAULT_COLUMNS.slice();
export function setVisibleColumns(value) {
  visibleColumns = value;
}

// Per-column pixel widths, keyed by column key, persisted across sessions (#76:
// resizable columns). A missing key falls back to `defaultColumnWidth`. The
// table is `table-layout: fixed`, so a header-cell width governs its column.
export let columnWidths = {};
export function setColumnWidths(value) {
  columnWidths = value;
}

// Sort: which column and which direction (1 asc, -1 desc). A view concern, like
// grouping — it never reorders `tracks`.
export let sortKey = null;
export function setSortKey(value) {
  sortKey = value;
}
export let sortDir = 1;
export function setSortDir(value) {
  sortDir = value;
}

// Some files were put in an order by hand — a drag, or a match against a release
// (#198). Kept apart from the sort rather than expressed by dropping it: the
// sort is also what holds the FOLDERS in place, so clearing it moved every
// group in the library to release three files. The flag only says the sorted
// column no longer describes every row, which the header shows.
export let manualOrder = false;
export function setManualOrder(value) {
  manualOrder = value;
}

// Query controls keep small validated rule data; matching lives in Rust.
// An invalid query retains its previous complete result set.
export let filterText = "";
export function setFilterText(value) {
  filterText = value;
}
export let filterError = false;
export function setFilterError(value) {
  filterError = value;
}
export let filterQuery = { scope: null, needle: "", re: null };
export function setFilterQuery(value) {
  filterQuery = value;
}

// Grouping is purely a view concern (#20): "" | "folder" | "artist" | "album".
// It regroups rows visually but never reorders the `tracks` array, so the file
// order used by mapping (rename masks, Discogs import) is unaffected. Collapsed
// group keys persist across renders.
export let groupBy = "folder";
export function setGroupByValue(value) {
  groupBy = value;
}
export let groupSortDir = 1;
export function setGroupSortDir(value) {
  groupSortDir = value === -1 ? -1 : 1;
}
export const collapsedGroups = new Set();

// The dropped directories of a file-set drag-and-drop (#127), or null for an
// ordinary library. When set, the table's "drop" grouping buckets each track
// under the dropped folder it came from, with loose files under "Files".
export let dropFolders = null;
export function setDropFolders(value) {
  dropFolders = value;
}

// The root of the currently open session (the opened/dropped folder, or a
// file-set's common ancestor). Folder-group headers show the path relative to
// it — starting with the root's own name — so nested folders read like a tree
// (#129), matching what a reference tagger shows.
export let sessionRoot = "";
export function setSessionRoot(value) {
  sessionRoot = value;
}

// The open mode tab, and the row keyboard navigation treats as current.
export let currentMode = "tagger";
export function setCurrentMode(value) {
  currentMode = value;
}
export let activeRowPath = null;
export function setActiveRowPath(value) {
  activeRowPath = value;
}

// Swapping the source is a view change. Keep the exact staged plan identities
// and avoid the setters that publish changes to the local shared stage.
export function parkLocalWorkspaceData() {
  localWorkspaceParked = true;
  const snapshot = {
    tracks, previewPlan, previewInputPlan, diffByPath, applySelection,
    edits: new Map([...edits].map(([path, fields]) => [path, new Map(fields)])),
    selection: [...selection], pendingImportCover, previewSource, sessionRoot,
    dropFolders, activeRowPath,
  };
  setTracks([]);
  selectedSnapshot = null;
  previewPlan = null;
  previewInputPlan = null;
  diffByPath = null;
  applySelection = new Set();
  edits.clear();
  selection.clear();
  pendingImportCover = null;
  previewSource = null;
  sessionRoot = "";
  dropFolders = null;
  activeRowPath = null;
  return snapshot;
}

export function restoreLocalWorkspaceData(snapshot) {
  localWorkspaceParked = false;
  setTracks(snapshot.tracks);
  selectedSnapshot = null;
  ({ previewPlan, previewInputPlan, diffByPath, applySelection, pendingImportCover,
    previewSource, sessionRoot, dropFolders, activeRowPath } = snapshot);
  edits.clear();
  for (const [path, fields] of snapshot.edits) edits.set(path, fields);
  selection.clear();
  for (const path of snapshot.selection) selection.add(path);
}

// The last full SettingsDto read from the backend. `save_settings` overwrites
// settings.json with whatever DTO it is given, so every partial writer spreads
// this snapshot rather than sending its own fields alone.
export let savedSettings = {};
export function setSavedSettings(value) {
  savedSettings = value;
}

// Saved action groups (#57) and the shipped preset library (#137).
export let actionGroups = [];
export function setActionGroups(value) {
  actionGroups = value;
}

// Saved mask presets (#360): one shared pool the user drops into any mask input.
export let maskPresets = [];
export function setMaskPresets(value) {
  maskPresets = value;
}
export let builtinGroups = [];
export function setBuiltinGroups(value) {
  builtinGroups = value;
}

// One tag value off a track, empty string when absent — the reader every render
// path uses, so a missing field is never `undefined` in the DOM.
export function tag(track, key) {
  return track.tags[key] || "";
}

// The open library indexed by path. Held rather than built per call (#184):
// every caller wanting one file used to pay for a whole `Map` — or, worse, a
// linear scan — and those calls sit inside loops over the selection.
export function trackByPath() {
  return trackIndex;
}

/// One file by path, or undefined.
export function trackAt(path) {
  return trackIndex.get(path);
}
