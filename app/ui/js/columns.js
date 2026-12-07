import { COMMON_GROUPS, groupIcon } from './group-presentation.js';
import { reviewColumns } from './review-columns.js';
import { createComponentElement } from "../lib/component-elements.js";
// The table's columns and its grouping menu (#43, #143 split them out of
// app.js).
//
// Which columns exist, what they are called, and the popover that picks and
// reorders them; plus the grouping selector, which shares the same field list.
// The chosen columns and their widths live in the state module, since the table
// renderer reads them on every paint.
import { el, escapeHtml, ico, toast } from "./dom.js";
import { invoke } from "./invoke.js";
import { hooks } from "./hooks.js";
import { EXTENDED_FIELDS, KNOWN_CUSTOM_LABELS, VIRTUAL_COLUMNS, fieldLabel } from "./fields.js";
import { currentLang, t } from "./i18n.js";
import { isFieldLocked } from "./locks.js";
import { placeholderToken } from "./placeholders.js";
import { groupByPref, saveGroupBy } from "./prefs.js";
import { enablePointerReorder } from "./reorder.js";
import {
  DEFAULT_COLUMNS, STANDARD_COLUMN_ORDER,
  ARTWORK_COLUMN_WIDTH,
  TABLE_DATA_COLUMN_OFFSET,
  collapsedGroups,
  columnWidths,
  diffByPath,
  groupBy,
  groupSortDir,
  setColumnWidths,
  setGroupByValue,
  setVisibleColumns,
  tracks,
  contentRevision,
  visibleColumns,
} from "./state.js";

// Column persistence keys and the narrowest a column may be dragged.
//
// These live HERE, with the code that uses them, and are not re-declared
// anywhere else. They were left behind in app.js by the #143 split while all
// their users moved out, which made every reference below an undefined
// identifier — silently, because the try/catch around each localStorage call
// swallowed the ReferenceError. The whole column configuration stopped
// persisting and header-grip resizing stopped working (#155).
const COLUMNS_STORAGE_KEY = "tagrex.columns";
const COLUMN_WIDTHS_STORAGE_KEY = "tagrex.colWidths";
const COLUMN_MIN_WIDTH = 20;

// ---- configurable columns (#43) ----
function allColumnKeys() {
  return [...new Set([
    ...STANDARD_COLUMN_ORDER,
    ...EXTENDED_FIELDS.filter(([key]) => key !== 'tracktotal').map(([key]) => key),
    ...Object.keys(KNOWN_CUSTOM_LABELS).map(key => 'custom:' + key),
    ...VIRTUAL_COLUMNS.map(([key]) => key),
    ...customColumns.map((c) => customColumnKey(c.id)),
  ])];
}

let stagedColumns = null;
let stagedColumnOrder = null;
let renderedColumns = '';
function tableColumnKeys() { return stagedColumns || visibleColumns; }
function setReviewColumns(on) {
  if (!on) { stagedColumns = null; stagedColumnOrder = null; }
  else {
    stagedColumnOrder ??= [...new Set([...visibleColumns, ...allColumnKeys()])];
    const next = reviewColumns(stagedColumnOrder, allColumnKeys(), [...(diffByPath?.values() || [])]);
    // Reconcile on blur: removing a column while typing would detach the editor.
    if (stagedColumns && el('tracks-body')?.querySelector('[contenteditable="true"]') &&
        stagedColumns.join('\0') !== next.join('\0')) return true;
    stagedColumns = next;
  }
  return false;
}
function syncTableColumns() {
  const signature = tableColumnKeys().join('\0');
  if (renderedColumns === signature) return false;
  renderTableHead();
  return true;
}

function columnLabel(key) {
  if (key === "file") return t("column.file");
  const custom = customColumnOf(key);
  if (custom) return custom.name;
  return fieldLabel(key);
}

// Build the "Group by" options (#43): the fixed groupings (Folder, Release id)
// plus every modeled tag field, so any column groups the table like the built-in
// ones. "By drop" is set only by a file-set drag-and-drop, so it's a hidden
// option. Also validates the persisted choice against the built list — an old or
// unknown key falls back to Folder (never the drop grouping, which is transient).
// Keys promoted above the fold in the group menu — the ones actually reached
// for. Everything else stays available below a separator, in field order.
const GROUP_COMMON = ['', ...COMMON_GROUPS];

// NB: distinct from groupLabel() below, which names a group HEADER (a folder or
// tag value). This one names a grouping KEY for the menu/tooltip.
function groupKeyLabel(value) {
  if (value === "") return t("group.none");
  if (value === "folder") return t("group.folder");
  if (value === "release") return t("group.release");
  if (value === "drop") return t("group.drop");
  return fieldLabel(value);
}

function populateGroupMenu() {
  const menu = el("group-menu");
  const rest = ['release', ...EXTENDED_FIELDS.map(([key]) => key)].filter(key => !GROUP_COMMON.includes(key));
  const row = (value) =>
    `<button type="button" class="col-menu-row tk-menu-item group-opt" data-group="${escapeHtml(value)}">${ico(groupIcon(value))}<span>${escapeHtml(groupKeyLabel(value))}</span><span class="group-sort-arrow" aria-hidden="true" hidden>${ico("chevron-right")}</span></button>`;
  menu.innerHTML =
    GROUP_COMMON.map(row).join("") + row("drop") +
    `<div class="col-menu-sep"></div>` +
    `<button type="button" class="col-menu-row tk-menu-item group-more" aria-controls="group-more-options" aria-expanded="false">${ico('more')}<span>${escapeHtml(t('toolbar.more'))}</span>${ico('chevron-right')}</button>` +
    `<div id="group-more-options" hidden>${rest.map(row).join('')}</div>`;
  // "drop" is set by the drag-drop flow, never picked here, so it isn't listed;
  // any other unknown persisted value falls back to Folder.
  const selectable = new Set([...GROUP_COMMON, ...rest]);
  if (groupBy !== "drop" && !selectable.has(groupBy)) {
    setGroupByValue("folder");
    saveGroupBy(groupBy);
  }
  syncGroupButton();
  const expanded = rest.includes(groupBy);
  menu.querySelector('#group-more-options').hidden = !expanded;
  menu.querySelector('.group-more').setAttribute('aria-expanded', String(expanded));
}

// Reflect the current key onto the button + the menu's checkmarks. The button
// tints whenever grouping is on, so "am I grouped?" is answerable at a glance.
// This owns the button's title and accessible name: the button carries no
// data-i18n of its own (#425), or the static-text pass at start-up would
// replace "Group by: Folder" with a generic description.
function syncGroupButton() {
  const btn = el("group-btn");
  const label = t("group.buttonLabel", { key: groupKeyLabel(groupBy) });
  btn.title = label;
  btn.setAttribute("aria-label", label);
  btn.classList.toggle("active", groupBy !== "");
  el("group-menu")
    .querySelectorAll(".group-opt")
    .forEach((button) => {
      const active = button.dataset.group === groupBy;
      button.classList.toggle("checked", active);
      if (button.dataset.group === "drop") button.hidden = !active;
      const arrow = button.querySelector(".group-sort-arrow");
      arrow.hidden = !(active && groupBy);
      arrow.classList.toggle("down", groupSortDir === -1);
      if (arrow.hidden) button.removeAttribute("aria-description");
      else button.setAttribute("aria-description", t(groupSortDir === 1 ? "group.ascending" : "group.descending"));
    });
}

// One way in for every grouping change (menu pick, preset apply, library open),
// so the button, the menu and the persisted pref can't drift apart.
function setGroupBy(value, { persist = true, rerender = true } = {}) {
  setGroupByValue(value);
  if (persist) saveGroupBy(groupBy);
  collapsedGroups.clear();
  syncGroupButton();
  if (rerender) hooks.renderTracks();
}

// Sensible starting width for a column the user hasn't resized yet. The file
// name is the widest; short numeric/code fields start narrow.
function defaultColumnWidth(key) {
  if (key === "file" || key === "path") return 240;
  if (["year", "track", "tracktotal", "disc", "bpm", "key", "length", "size", "bitrate", "channels", "sample_rate", "format"].includes(key)) return 70;
  if (["artist", "title", "album", "albumartist", "composer"].includes(key)) return 160;
  return 130;
}

function columnWidth(key) {
  return columnWidths[key] || defaultColumnWidth(key);
}

// ---- mask-defined columns (#150) ----
//
// A column whose value is a mask rendered per row, so a derived value — "artist
// — title", a catalogue number beside the year, the bitrate — can be a column
// without being a tag.
//
// Rendering happens in Rust: the mask engine is one grammar serving both
// directions (architecture.md), and a renderer reimplemented here would be a
// second one drifting from it. A round-trip per cell per repaint is impossible,
// so the whole column is rendered in one call and cached against the paths,
// refreshed when the pattern or the track list changes.
const CUSTOM_COLUMNS_STORAGE_KEY = "tagrex.customColumns";
const CUSTOM_PREFIX = "custom:";

// [{ id, name, pattern, align }]. `id` is only ever generated here, so it stays
// a safe suffix for the column key.
let customColumns = [];
// id -> Map<path, rendered>. Dropped wholesale when a definition changes.
const customValues = new Map();
let customGeneration = 0;
let customLibrary = tracks;
let customRevision = contentRevision;
function bindCustomSubject() {
  customLibrary = tracks;
  customRevision = contentRevision;
}
function ensureCustomSubject() {
  if (customLibrary !== tracks || customRevision !== contentRevision) invalidateCustomColumns();
}

function loadCustomColumns() {
  const saved = readStoredJson(CUSTOM_COLUMNS_STORAGE_KEY);
  if (!Array.isArray(saved)) return;
  customColumns = saved
    .filter((c) => c && typeof c.id === "string" && typeof c.pattern === "string")
    .map((c) => ({
      id: c.id,
      name: typeof c.name === "string" && c.name ? c.name : c.pattern,
      pattern: c.pattern,
      align: ["left", "center", "right"].includes(c.align) ? c.align : "left",
    }));
}

function saveCustomColumns() {
  writeStored(CUSTOM_COLUMNS_STORAGE_KEY, JSON.stringify(customColumns));
}

function customColumnKey(id) {
  return CUSTOM_PREFIX + id;
}

function customColumnOf(key) {
  if (!key.startsWith(CUSTOM_PREFIX)) return null;
  const id = key.slice(CUSTOM_PREFIX.length);
  return customColumns.find((c) => c.id === id) || null;
}

// The rendered value for one row, or "" until the batch answers.
function customColumnValue(key, path) {
  const column = customColumnOf(key);
  if (!column) return "";
  return customValues.get(column.id)?.get(path) ?? "";
}

// All missing visible patterns share one backend metadata snapshot per path.
// Existing rows survive scoped Apply/Undo invalidation; a bad pattern blanks
// only its own values instead of rejecting the other requested columns.
async function refreshCustomColumns(paths) {
  ensureCustomSubject();
  const shown = tableColumnKeys().map(customColumnOf).filter(Boolean);
  const needed = shown.filter((column) => {
    const cached = customValues.get(column.id);
    return !cached || paths.some((path) => !cached.has(path));
  });
  if (!needed.length || !paths.length) return false;
  const missing = paths.filter((path) => needed.some((column) => !customValues.get(column.id)?.has(path)));
  const mine = ++customGeneration;
  const library = tracks, revision = contentRevision;
  const current = () => mine === customGeneration && library === tracks && revision === contentRevision &&
    needed.every((column) => customColumnOf(customColumnKey(column.id)) === column);
  try {
    const rendered = await invoke("render_columns", { patterns: needed.map((column) => column.pattern), paths: missing });
    if (!current()) return false;
    needed.forEach((column, index) => {
      const cached = customValues.get(column.id) || new Map();
      missing.forEach((path, row) => cached.set(path, rendered[index]?.[row] ?? ''));
      customValues.set(column.id, cached);
    });
    return true;
  } catch {
    // Transient I/O failures leave uncached rows retryable. Invalid patterns
    // are represented by null columns in a successful backend response.
    return false;
  }
}

// Definition changes invalidate in-flight work as well as cached values.
function invalidateCustomColumn(id) {
  customGeneration++;
  customValues.delete(id);
}

// With known changed paths preserve the remaining cached rows. A full reread,
// library switch or rename uses the no-argument form to invalidate everything.
function customColumnAffected(column, fields) {
  if (!fields) return true; // unknown/block/name changes require fresh values
  const tokens = [...column.pattern.matchAll(/%([^%]+)%/g)]
    .map(match => match[1].split(":")[0].toLowerCase());
  return column.pattern.includes("$") || tokens.some(token => token.startsWith("_")) ||
    tokens.some(token => fields.has(token)) ||
    (tokens.some(token => token === "side" || token === "position") && ["disc", "track", "media"].some(field => fields.has(field)));
}
function invalidateCustomColumns(paths = null, fieldsByPath = null) {
  customGeneration++;
  if (paths) {
    const changed = new Set(paths);
    for (const [id, cached] of customValues) {
      const column = customColumns.find(column => column.id === id);
      for (const path of changed) {
        if (!column || customColumnAffected(column, fieldsByPath?.get(path))) cached.delete(path);
      }
    }
  } else customValues.clear();
  bindCustomSubject();
}

// Render whatever the visible mask columns need for the current track list and
// repaint if anything arrived. The one call site for "make the columns current".
async function refreshCustomColumnCells() {
  if (await refreshCustomColumns(tracks.map((t) => t.path))) hooks.renderTracks();
}

// A direct cell write changes one file. Hidden columns are invalidated lazily;
// visible affected columns keep their other cached rows and repaint with the
// caller, so this path never triggers a second whole-table/model rebuild.
async function refreshCustomColumnPath(path, field) {
  const mine = ++customGeneration;
  bindCustomSubject();
  const library = tracks, revision = contentRevision;
  const current = (column) => mine === customGeneration && library === tracks && revision === contentRevision &&
    customColumnOf(customColumnKey(column.id)) === column;
  const shown = new Set(visibleColumns);
  for (const column of customColumns) {
    const tokens = [...column.pattern.matchAll(/%([^%]+)%/g)]
      .map((match) => match[1].split(":")[0].toLowerCase());
    const affected = !field || column.pattern.includes("$") || tokens.includes(field) ||
      tokens.some((token) => token.startsWith("_")) ||
      (tokens.some((token) => token === "side" || token === "position") && ["disc", "track", "media"].includes(field));
    if (!affected) continue;
    const cached = customValues.get(column.id);
    if (!shown.has(customColumnKey(column.id))) {
      cached?.delete(path);
      continue;
    }
    try {
      // render_column is explicitly per-file: it provides no batch index or
      // total context, so passing one path preserves every supported mask.
      const [value = ""] = await invoke("render_column", { pattern: column.pattern, paths: [path] });
      if (!current(column)) continue;
      const values = customValues.get(column.id) || new Map();
      values.set(path, value);
      customValues.set(column.id, values);
    } catch {
      if (current(column)) cached?.delete(path);
    }
  }
}

function upsertCustomColumn(column) {
  const at = customColumns.findIndex((c) => c.id === column.id);
  if (at >= 0) customColumns[at] = column;
  else customColumns.push(column);
  invalidateCustomColumn(column.id);
  saveCustomColumns();
}

function removeCustomColumn(id) {
  customColumns = customColumns.filter((c) => c.id !== id);
  invalidateCustomColumn(id);
  saveCustomColumns();
  applyColumns(visibleColumns.filter((k) => k !== customColumnKey(id)));
  renderColumnsMenu();
  // Removing a definition can invalidate an unfinished shared batch. Make the
  // remaining shown columns current even when their first answer was discarded.
  refreshCustomColumnCells();
}

// ---- the mask-column editor (#150) ----
//
// One modal serving both "add" and "edit": which it is depends on whether it was
// opened with an existing column. Ids are minted here and never come from
// storage input, so a column key stays a safe string.
let editingColumn = null;
let editingAlign = "left";

function setColumnAlign(align) {
  editingAlign = align;
  el("colmask-align")
    .querySelectorAll(".seg-btn")
    .forEach((b) => b.classList.toggle("active", b.dataset.align === align));
}

function openColumnEditor(column) {
  editingColumn = column;
  // Set here rather than by data-i18n, which only knows one of the two (#426).
  el("colmask-title").textContent = t(column ? "colmask.editTitle" : "colmask.title");
  el("colmask-ok").textContent = t(column ? "action.save" : "colmask.title");
  el("colmask-name").value = column ? column.name : "";
  el("colmask-pattern").value = column ? column.pattern : "";
  setColumnAlign(column ? column.align : "left");
  el("colmask-modal").hidden = false;
  el("colmask-pattern").focus();
}

function closeColumnEditor() {
  el("colmask-modal").hidden = true;
  editingColumn = null;
}

async function commitColumnEditor() {
  const pattern = el("colmask-pattern").value.trim();
  if (!pattern) {
    toast(t("toast.columns.needPattern"), true);
    return;
  }
  // Check the pattern before storing it, so a typo is reported once, here,
  // rather than silently blanking the column on every repaint.
  try {
    await invoke("render_column", { pattern, paths: [] });
  } catch (e) {
    toast(String(e), true);
    return;
  }
  const column = {
    id: editingColumn ? editingColumn.id : `c${Date.now().toString(36)}`,
    // An unnamed column is labelled by its own pattern, which beats "Column 3".
    name: el("colmask-name").value.trim() || pattern,
    pattern,
    align: editingAlign,
  };
  const isNew = !editingColumn;
  upsertCustomColumn(column);
  closeColumnEditor();
  // A new column is shown straight away — it was just asked for.
  if (isNew) applyColumns([...visibleColumns, customColumnKey(column.id)]);
  else {
    renderTableHead();
    hooks.renderTracks();
  }
  renderColumnsMenu();
  await refreshCustomColumnCells();
}

// ---- fit a column to its content (#151) ----
//
// A library of long album titles leaves every column truncated until each one is
// dragged wider by hand, which is a lot of dragging for something the browser can
// work out.
//
// Measuring is delegated to the browser rather than reimplemented: the fixed
// layout and the explicit widths come off for one synchronous read, the natural
// widths are taken, and everything goes back. That is exactly what "fit to
// content" means, it costs one reflow for the whole table rather than a
// measurement per cell, and it needs no second copy of what each cell renders —
// nested markup, badges and the two-line file cell are all accounted for because
// the browser is laying them out for real.
const AUTOFIT_STORAGE_KEY = "tagrex.autofitColumns";

// Natural width per key, in one pass. Reads happen after the class is on and
// before anything is written back, so the browser flushes layout once.
function measureColumns(keys) {
  const table = el("tracks");
  const headers = [...table.querySelectorAll("thead th.sortable:not(.artwork-col)")];
  const saved = headers.map((th) => th.style.width);
  for (const th of headers) th.style.width = "";
  // The table only holds the rows the window shows (#189), so the widest value
  // in a column usually has no row to be measured. The renderer lends us one for
  // the duration of the read — the browser still does the measuring, which is
  // what makes this honest about badges, two-line cells and the value font.
  const unmountMeasureRows = hooks.mountMeasureRows(keys);
  table.classList.add("measuring");
  const natural = new Map();
  for (const th of headers) {
    if (keys.includes(th.dataset.sort)) {
      natural.set(th.dataset.sort, th.getBoundingClientRect().width);
    }
  }
  table.classList.remove("measuring");
  unmountMeasureRows();
  headers.forEach((th, index) => (th.style.width = saved[index]));
  return natural;
}

// Fit `keys` and persist the result — a fitted width is an ordinary width, no
// different from a dragged one, so it is stored, restored and resizable after.
//
// Fit the actual contents, without an arbitrary upper limit. Manual resizing
// can then make any individual column smaller or larger.
function fitColumns(keys) {
  const natural = measureColumns(keys);
  if (!natural.size) return;
  for (const [key, width] of natural) {
    const clamped = Math.max(width, COLUMN_MIN_WIDTH);
    columnWidths[key] = Math.round(clamped);
  }
  saveColumnWidths();
  renderTableHead();
}

function fitColumn(key) {
  fitColumns([key]);
}

function fitAllColumns() {
  fitColumns(tableColumnKeys().slice());
}

// Sticky mode: re-fit whenever what the table shows changes.
function autofitEnabled() {
  return readStored(AUTOFIT_STORAGE_KEY) === "1";
}

function setAutofit(on) {
  writeStored(AUTOFIT_STORAGE_KEY, on ? "1" : "0");
  if (on) fitAllColumns();
}

// What the last automatic fit was computed for. Re-fitting on every paint would
// be wasteful and visibly jumpy — the table repaints on every row click, and a
// selection change moves no text. So a fit is redone only when something that
// can change a cell's contents changes: the rows, the columns, the diff state
// (which reveals old values under the new ones) or the value font.
let lastAutofitSignature = null;

function autofitSignature() {
  return [
    tracks.length,
    tableColumnKeys().join(","),
    diffByPath ? diffByPath.size : 0,
    document.body.className,
    getComputedStyle(document.body).getPropertyValue("--table-font-size"),
  ].join("|");
}

// Called at the end of every table paint.
function maybeAutofit() {
  if (!autofitEnabled()) return;
  const signature = autofitSignature();
  if (signature === lastAutofitSignature) return;
  lastAutofitSignature = signature;
  fitAllColumns();
}

// View state (does not change what's on disk). Sorting reorders the `tracks`
// array itself so position-based mapping (rename masks, Discogs import) follows
// the visible order; filtering only hides rows.
// Filtering (#44). `filterText` is the raw query as typed (case is significant
// in regex/case-sensitive mode, so it is NOT pre-lowercased). Regex and
// case-sensitivity are persisted display prefs. A field-scoped query
// (`artist:aphex`) narrows the match to one column. `filterQuery` is the parsed
// form (re-derived by recompileFilter whenever the text or flags change) so the
// per-row test stays cheap; `filterError` flags a regex that failed to compile.
const PRESETS_STORAGE_KEY = "tagrex.filterPresets";
setGroupByValue(groupByPref());
// The dropped directories of a file-set drag-and-drop (#127), or null for an
// ordinary library. When set, the table's "drop" grouping buckets each track
// under the dropped folder it came from, with loose files under "Files".
// The root of the currently open session (the opened/dropped folder, or a
// file-set's common ancestor). Folder-group headers show the path relative to
// it — starting with the root's own name — so nested folders read like a tree
// (#129), matching what a reference tagger shows.

function renderTableHead() {
  renderedColumns = tableColumnKeys().join("\0");
  const table = el("tracks");
  const row = table.querySelector("thead tr");
  row.querySelectorAll("th.sortable, th.table-fill").forEach((th) => th.remove());
  row.querySelector('th.sel')?.setAttribute('aria-colindex', '1');
  table.style.setProperty('--artwork-column-width', `${ARTWORK_COLUMN_WIDTH}px`);
  const artwork = document.createElement('th');
  artwork.className = 'sortable artwork-col';
  artwork.dataset.sort = 'artwork';
  artwork.style.width = `${ARTWORK_COLUMN_WIDTH}px`;
  artwork.setAttribute('aria-colindex', '2');
  artwork.setAttribute('aria-label', t('table.artwork.embedded'));
  const artworkSort = createComponentElement('button', { variant: 'ghost', size: 'icon-sm' });
  artworkSort.type = 'button';
  artworkSort.className = 'artwork-sort';
  artworkSort.dataset.artworkSort = '';
  artworkSort.setAttribute('aria-label', t('table.artwork.sort'));
  artworkSort.title = t('table.artwork.sort');
  artworkSort.innerHTML = ico('image');
  artworkSort.addEventListener('click', event => {
    event.stopPropagation();
    document.dispatchEvent(new CustomEvent('tagrex:sort-artwork'));
  });
  const artworkIndicator = document.createElement('span');
  artworkIndicator.className = 'sort-ind';
  artworkIndicator.setAttribute('aria-hidden', 'true');
  artworkIndicator.innerHTML = ico('tri-up');
  artworkSort.append(artworkIndicator);
  artwork.append(artworkSort);
  row.append(artwork);
  for (const [index, key] of tableColumnKeys().entries()) {
    const th = document.createElement("th");
    th.dataset.sort = key;
    th.className = "sortable";
    th.tabIndex = 0;
    th.setAttribute('aria-colindex', String(index + TABLE_DATA_COLUMN_OFFSET + 1));
    th.style.width = `${columnWidth(key)}px`;
    // Name the mask placeholder that addresses this column (#148). The column
    // header is where someone is already looking when they wonder what to write
    // for a field, and the spelling is not always guessable — Catalogue # is
    // %catalognumber%. Columns no placeholder addresses (File, Position) get
    // their label alone.
    const custom = customColumnOf(key);
    if (custom) {
      // A mask column names its pattern instead of a placeholder — the pattern
      // IS the answer to "where does this value come from?" (#150). An unnamed
      // column is labelled by its pattern already, so don't print it twice.
      th.title =
        custom.name === custom.pattern ? custom.pattern : `${custom.name} · ${custom.pattern}`;
      th.classList.add(`align-${custom.align}`);
    } else {
      // The Length column is addressed by a file placeholder rather than a tag
      // one, and it is spelled with the leading underscore the technical
      // placeholders use (#147) — so the header still answers "what do I write
      // for this?" (#172).
      const token = placeholderToken(key === "length" ? "_length" : key);
      th.title = key.startsWith("custom:") ? `${columnLabel(key)} · ${key}` : token ? `${columnLabel(key)} · ${token}` : columnLabel(key);
    }
    // A locked column says so in its header (#48): its cells refuse to be
    // edited and no operation will change them, and a column that quietly did
    // less than the rest would read as a bug.
    const lockedColumn = isFieldLocked(key);
    if (lockedColumn) {
      th.classList.add("locked");
      th.title = t("columns.lockedTitle", { title: th.title });
    }
    // A drag grip on the right edge resizes the column; a label span keeps the
    // header text clipping (ellipsis) independent of the grip.
    th.innerHTML =
      `<span class="th-label">${escapeHtml(columnLabel(key))}` +
      (lockedColumn ? `<span class="th-lock">${ico("lock")}</span>` : "") +
      `<span class="sort-ind" aria-hidden="true">${ico("tri-up")}</span></span>` +
      `<span class="col-resize" data-key="${escapeHtml(key)}"></span>`;
    // Drag the header itself to reorder (#89) — the direct version of the
    // Columns popover's grips, over the same order model. File is structural and
    // stays first, so it is not a handle and not a target.
    th.dataset.key = key;
    if (key !== "file") {
      enablePointerReorder(th, th, row, "th.sortable:not(.artwork-col)", moveColumn, { axis: "x" });
    }
    row.appendChild(th);
  }
  const fill = document.createElement('th');
  fill.className = 'table-fill';
  fill.setAttribute('aria-hidden', 'true');
  row.append(fill);
  hooks.updateSortIndicators();
}

// The two localStorage calls, wrapped as narrowly as the failure they tolerate:
// storage being unavailable or full. Everything else stays outside the try, so a
// mistake in the surrounding code throws where it can be seen instead of being
// mistaken for "storage wasn't there" — which is exactly how #155 hid for so long.
function readStored(key) {
  try {
    return localStorage.getItem(key);
  } catch (e) {
    return null; // storage unavailable — fall back to defaults
  }
}

function writeStored(key, value) {
  try {
    localStorage.setItem(key, value);
  } catch (e) {
    /* storage unavailable or full — the preference just won't persist */
  }
}

function saveColumns() {
  writeStored(COLUMNS_STORAGE_KEY, JSON.stringify(visibleColumns));
}

function saveColumnWidths() {
  writeStored(COLUMN_WIDTHS_STORAGE_KEY, JSON.stringify(columnWidths));
}

// Parse stored JSON, treating malformed content as absent — a hand-edited or
// half-written value is data, not a bug in this file.
function readStoredJson(key) {
  const raw = readStored(key);
  if (raw === null) return null;
  try {
    return JSON.parse(raw);
  } catch (e) {
    return null;
  }
}

// Load saved widths; keep only known keys with a sane positive number.
function loadColumnWidths() {
  const saved = readStoredJson(COLUMN_WIDTHS_STORAGE_KEY);
  if (!saved || typeof saved !== "object") return;
  const known = new Set(allColumnKeys());
  for (const [key, w] of Object.entries(saved)) {
    if (known.has(key) && Number.isFinite(w) && w >= COLUMN_MIN_WIDTH) {
      columnWidths[key] = Math.round(w);
    }
  }
}

// Load the saved column choice; drop unknown keys and force "file" first.
function loadColumns() {
  const saved = readStoredJson(COLUMNS_STORAGE_KEY);
  if (!Array.isArray(saved) || !saved.length) return;
  const known = new Set(allColumnKeys());
  // A saved standalone total becomes Track if the layout had hidden Track.
  const restored = saved.includes('track') ? saved : saved.map(key => key === 'tracktotal' ? 'track' : key);
  const cols = ["file", ...new Set(restored.filter(key => known.has(key) && key !== "file"))];
  if (cols.length > 1 || saved.includes("file")) setVisibleColumns(cols);
}

// Apply a new column set: persist, rebuild the header, repaint rows.
// Move one column to where it was dropped, for both gestures that reorder them
// (#43 in the popover, #89 on the header itself): `past` means the drop landed
// on the far half of the target, so the dragged column goes after it.
//
// File is structural — always shown, always first — so it is neither dragged nor
// dropped onto, and the order worked on here leaves it out entirely;
// `applyColumns` puts it back in front.
function moveColumn(dragged, target, past) {
  if (stagedColumns) {
    if (target === 'file' || dragged === 'file' || !stagedColumns.includes(target)) return;
    const order = stagedColumns.filter(key => key !== dragged);
    order.splice(order.indexOf(target) + Number(past), 0, dragged);
    stagedColumnOrder = stagedColumnOrder.filter(key => key !== dragged);
    stagedColumnOrder.splice(stagedColumnOrder.indexOf(target) + Number(past), 0, dragged);
    stagedColumns = order; renderTableHead(); hooks.renderTracks(); renderColumnsMenu(); return;
  }
  if (target === "file" || !visibleColumns.includes(target)) return;
  const order = visibleColumns.filter((k) => k !== "file");
  order.splice(order.indexOf(dragged), 1);
  let to = order.indexOf(target);
  if (past) to += 1;
  order.splice(to, 0, dragged);
  applyColumns(order);
  renderColumnsMenu();
}

function applyColumns(cols) {
  const deduped = [...new Set(cols)].filter((k) => k !== "file");
  setVisibleColumns(["file", ...deduped]);
  saveColumns();
  renderTableHead();
  hooks.renderTracks();
}

// Reset columns to the default set, visibility, and widths (#91).
function resetColumns() {
  // Turn the sticky fit off first: leaving it on would re-fit immediately and
  // the defaults would never be seen (#151).
  writeStored(AUTOFIT_STORAGE_KEY, "0");
  setColumnWidths({});
  try {
    localStorage.removeItem(COLUMN_WIDTHS_STORAGE_KEY);
  } catch (e) {
    /* storage unavailable — nothing was persisted to clear */
  }
  applyColumns(DEFAULT_COLUMNS.slice()); // persists + rebuilds head/rows
  renderColumnsMenu();
}

// ---- column picker popover (#43) ----

let columnsMenuSignature = '';
let columnsMenuFocusFrame = 0;
function renderColumnsMenu() {
  const menu = el("columns-menu");
  const signature = JSON.stringify([
    currentLang(), tableColumnKeys(), customColumns, autofitEnabled(),
    allColumnKeys().map(columnLabel),
    ['columns.add', 'columns.addTitle', 'columns.fit', 'columns.fitTitle', 'columns.autofit', 'columns.autofitTitle', 'columns.reset', 'columns.alwaysShown', 'columns.hidden'].map((key) => t(key)),
  ]);
  if (signature === columnsMenuSignature && menu.querySelector('.col-menu-actions')) return;
  columnsMenuSignature = signature;
  cancelAnimationFrame(columnsMenuFocusFrame);
  const scrollTop = menu.querySelector('.column-options')?.scrollTop || 0;
  const focusKey = menu.contains(document.activeElement) ? document.activeElement.closest('.col-menu-row')?.dataset.key : null;
  menu.innerHTML = "";
  const options = document.createElement("div");
  options.className = "column-options";
  let scrollIdle;
  options.addEventListener('scroll', () => {
    options.classList.add('is-scrolling');
    clearTimeout(scrollIdle);
    scrollIdle = setTimeout(() => options.classList.remove('is-scrolling'), 650);
  }, {passive:true});
  for (const key of tableColumnKeys()) options.appendChild(colMenuRow(key, true));
  const hidden = allColumnKeys().filter((k) => !tableColumnKeys().includes(k));
  if (hidden.length) {
    const sep = document.createElement("div");
    sep.className = "col-menu-sep";
    sep.textContent = t("columns.hidden");
    options.appendChild(sep);
    for (const key of hidden) options.appendChild(colMenuRow(key, false));
  }
  // Actions stay outside the scrolling list, inside the same rounded surface.
  const actions = document.createElement("div");
  actions.className = "col-menu-actions";

  // Defining a new mask column (#150) belongs with the list of columns, since
  // that is where someone goes looking for one that isn't there.
  const add = createComponentElement("button");
  add.type = "button";
  add.className = "column-action";
  add.textContent = t("columns.add");
  add.title = t("columns.addTitle");
  add.addEventListener("click", () => {
    menu.hidden = true;
    openColumnEditor(null);
  });
  actions.appendChild(add);

  // Width options precede column visibility; one-shot Fit and persistent
  // Autofit keep their distinct action/toggle semantics.
  const fitFoot = document.createElement("div");
  fitFoot.className = "column-fit-options";
  const fit = createComponentElement("button");
  fit.type = "button";
  fit.className = "text-btn column-fit-action";
  fit.textContent = t("columns.fit");
  fit.title = t("columns.fitTitle");
  fit.addEventListener("click", () => {
    menu.hidden = true;
    fitAllColumns();
  });
  fitFoot.appendChild(fit);

  const autoRow = document.createElement("label");
  autoRow.className = "col-menu-row col-autofit";
  const autoBox = document.createElement("input");
  autoBox.type = "checkbox";
  autoBox.checked = autofitEnabled();
  autoBox.addEventListener("change", () => setAutofit(autoBox.checked));
  const autoLabel = document.createElement("span");
  autoLabel.className = "col-menu-label";
  autoLabel.textContent = t("columns.autofit");
  autoRow.title = t("columns.autofitTitle");
  autoRow.append(autoBox, autoLabel);
  fitFoot.appendChild(autoRow);

  // Reset-to-default footer (#91): default set, order, visibility, and widths.
  const reset = createComponentElement("button");
  reset.type = "button";
  reset.className = "column-action";
  reset.textContent = t("columns.reset");
  reset.title = t("columns.resetTitle");
  reset.addEventListener("click", resetColumns);
  actions.appendChild(reset);
  menu.append(fitFoot, options, actions);
  options.scrollTop = scrollTop;
  // The native-checkbox bridge mounts during the microtask flush. Restore
  // focus to its final button after that flush, rather than its hidden proxy.
  if (focusKey) columnsMenuFocusFrame = requestAnimationFrame(() => {
    columnsMenuFocusFrame = 0;
    if (menu.hidden) return;
    const row = [...options.querySelectorAll('.col-menu-row')].find(row => row.dataset.key === focusKey);
    row?.querySelector('[role="checkbox"],input[type="checkbox"]')?.focus({preventScroll:true});
  });
}

function colMenuRow(key, visible) {
  const isFile = key === "file";
  const row = document.createElement("div");
  row.className = `col-menu-row${visible ? '' : ' is-hidden'}`;
  row.dataset.key = key;

  const grip = document.createElement("span");
  grip.className = "col-grip";
  grip.innerHTML = ico("grip");
  if (visible && !isFile) {
    grip.title = t("action.dragToReorder");
    enablePointerReorder(grip, row, el("columns-menu"), ".col-menu-row", moveColumn);
  } else {
    grip.style.visibility = "hidden";
  }

  const box = document.createElement("input");
  box.type = "checkbox";
  box.checked = visible;
  box.disabled = isFile || !!stagedColumns; // Staged derives visibility from pending changes
  box.addEventListener("change", () => {
    applyColumns(box.checked ? [...visibleColumns, key] : visibleColumns.filter((k) => k !== key));
    renderColumnsMenu();
    // A mask column being shown for the first time has nothing cached yet (#150).
    if (box.checked && customColumnOf(key)) refreshCustomColumnCells();
  });

  const label = document.createElement("span");
  label.className = "col-menu-label";
  label.textContent = isFile ? t("column.alwaysShown", { name: columnLabel(key) }) : columnLabel(key);

  row.append(grip, box, label);
  row.addEventListener('click', event => {
    if (!event.target.closest('input, button, .col-grip') && !box.disabled) box.click();
  });

  // A mask column is defined by the user, so it can be edited and deleted from
  // the same row that shows it (#150). A tag column has nothing to edit.
  const custom = customColumnOf(key);
  if (custom) {
    row.title = custom.pattern;

    const edit = createComponentElement("button");
    edit.type = "button";
    edit.className = "icon col-row-btn";
    edit.innerHTML = ico("rename");
    edit.title = t("columns.editThis", { pattern: custom.pattern });
    edit.setAttribute("aria-label", t("columns.editAria", { name: custom.name }));
    edit.addEventListener("click", (e) => {
      e.preventDefault();
      e.stopPropagation();
      openColumnEditor(custom);
    });
    const remove = createComponentElement("button");
    remove.type = "button";
    remove.className = "icon col-row-btn";
    remove.innerHTML = ico("close");
    remove.title = t("columns.removeThis");
    remove.setAttribute("aria-label", t("columns.removeAria", { name: custom.name }));
    remove.addEventListener("click", (e) => {
      e.preventDefault();
      e.stopPropagation();
      removeCustomColumn(custom.id);
    });
    row.append(edit, remove);
  }
  return row;
}

export {
  COLUMN_MIN_WIDTH,
  allColumnKeys,
  tableColumnKeys, setReviewColumns, syncTableColumns,
  applyColumns,
  customColumnOf,
  customColumnValue,
  invalidateCustomColumns,
  loadCustomColumns,
  refreshCustomColumnCells,
  refreshCustomColumnPath,
  autofitEnabled,
  setAutofit,
  fitAllColumns,
  fitColumn,
  maybeAutofit,
  columnLabel,
  columnWidth,
  defaultColumnWidth,
  loadColumnWidths,
  loadColumns,
  populateGroupMenu,
  renderColumnsMenu,
  renderTableHead,
  saveColumnWidths,
  setGroupBy,
  syncGroupButton,
};

// ---- wire up the mask-column editor (#150) ----
el("colmask-align").addEventListener("click", (e) => {
  const btn = e.target.closest(".seg-btn");
  if (btn) setColumnAlign(btn.dataset.align);
});
el("colmask-cancel").addEventListener("click", closeColumnEditor);
el("colmask-close").addEventListener("click", closeColumnEditor);
el("colmask-ok").addEventListener("click", commitColumnEditor);
el("colmask-modal").addEventListener("click", (e) => {
  if (e.target === el("colmask-modal")) closeColumnEditor();
});
el("colmask-pattern").addEventListener("keydown", (e) => {
  if (e.key === "Enter") {
    e.preventDefault();
    commitColumnEditor();
  }
});
