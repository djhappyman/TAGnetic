import { captureRemoteTools, currentRemoteSource, isRemoteWorkspaceActive, remoteTaggingAvailable } from './workspace-source.js';
import { workingField } from './working-values.js';
import { importedValue, recordLiveField, liveInputChanged } from "./live-preview.js";
import { attachGenrePicker } from "../lib/genre-picker";
import { createComponentElement } from "../lib/component-elements.js";
// The EDITOR field grid (#35, #143 split it out of app.js).
//
// The table only edits four columns, but every field the model knows is already
// in `tracks[].tags` — this exposes the rest, including custom ones. Edits are
// staged into the shared buffer and previewed with everything else, so nothing
// here writes.
import { confirmDialog, el, escapeHtml, ico, toast } from "./dom.js";
import { list, planText, t as tr, tn } from "./i18n.js";
import { invoke } from "./invoke.js";
import {
  edits,
  contentRevision,
  captureSelection,
  isSelectionCurrent,
  previewPlan,
  diffByPath,
  sharedStagingEnabled,
  savedSettings,
  selectedPaths,
  setPreviewPlan,
  setPreviewSource,
  trackAt,
  tracks,
} from "./state.js";
import { EXTENDED_FIELDS, customLabel, fieldLabel as catalogueLabel } from "./fields.js";
import { isFieldLocked, lockButton, lockedFieldKeys, reflectLockButton } from "./locks.js";
import { hooks } from "./hooks.js";

// Fields the user actually touched in the dialog, staged until they confirm.
let stagedFields = new Map();

// The value a file currently shows for a field: a pending edit if there is one,
// otherwise what's on disk.
function currentFieldValue(path, key) {
  return workingField(path, key).value;
}

// Preserve drafts and native input identity across table-only repaints. Hidden
// editors derive nothing; opening the tab catches up to the latest subject once.
let editorSubject = null;
let editorContent = null;
let editorPaths = new Set();
let editorLocks = "";
let editorLayout = null;
function fieldEditorLayout(paths) {
  const customs = new Set(), compilation = new Set();
  let supported = paths.length > 0;
  for (const path of paths) {
    const track = trackAt(path);
    for (const key of Object.keys(track?.tags || {})) if (key.startsWith('custom:')) customs.add(key);
    for (const key of edits.get(path)?.keys() || []) if (key.startsWith('custom:')) customs.add(key);
    if (track?.compilation_field) compilation.add(track.compilation_field); else supported = false;
  }
  return JSON.stringify([[...customs].sort(), [...compilation].sort(), supported]);
}
function hasEditorDraft() {
  const paths = selectedPaths();
  return stagedFields.size > 0 && paths.length === editorPaths.size && paths.every(path => editorPaths.has(path));
}
function resetFieldEditor({ preserveSubject = false } = {}) {
  stagedFields.clear();
  if (!preserveSubject) {
    editorSubject = null;
    editorContent = null;
    editorPaths.clear();
  }
  for (const input of el("fields-body").querySelectorAll('.field-input.dirty')) input.classList.remove('dirty');
}
function refreshFieldEditor({ force = false, resetDraft = false } = {}) {
  const scroller = el('subtab-editor').querySelector('.editor-scroll');
  const scrollTop = scroller?.scrollTop;
  const paths = selectedPaths();
  const sameSubject = paths.length === editorPaths.size && paths.every(path => editorPaths.has(path));
  if (!sameSubject || resetDraft) {
    stagedFields.clear();
    for (const input of el("fields-body").querySelectorAll('.field-input.dirty')) input.classList.remove('dirty');
  }
  if (el("panel-tagger").hidden || el("subtab-editor").hidden) return;
  const locks = JSON.stringify(lockedFieldKeys().sort());
  const content = new Map(paths.map(path => [path, [trackAt(path)?.tags, trackAt(path)?.tag_blocks,
    JSON.stringify([...(edits.get(path) || [])])]]));
  const sameContent = sameSubject && editorContent?.size === content.size && [...content].every(([path, entry]) =>
    entry.every((value, at) => value === editorContent.get(path)?.[at]));
  if (!force && !resetDraft && sameSubject && isSelectionCurrent(editorSubject) && (sameContent || stagedFields.size)) {
    if (locks !== editorLocks) {
      reflectFieldLocks();
      editorLocks = locks;
    }
    return;
  }
  if (!sameSubject || resetDraft) stagedFields = new Map();
  editorPaths = new Set(paths);
  editorContent = content;
  editorLocks = locks;
  editorSubject = captureSelection();
  el("fields-count").textContent = paths.length ? `· ${tn("unit.file", paths.length)}` : "";
  renderTagBlocks(paths);
  const layout = fieldEditorLayout(paths);
  if (!force && editorLayout === layout && el('fields-body').childElementCount) {
    refreshSharedStagedFields();
    reflectFieldLocks();
    if (scroller && scroller.scrollTop !== scrollTop) scroller.scrollTop = scrollTop;
    return;
  }
  editorLayout = layout;
  renderFieldEditor(paths);
  refreshSharedStagedFields();
  reflectFieldLocks();
  if (scroller && scroller.scrollTop !== scrollTop) scroller.scrollTop = scrollTop;
}

// Agent staging changes desired values, not the saved-track identity. Patch
// existing inputs so a title draft/caret survives a simultaneous album update.
function refreshSharedStagedFields(changed = null) {
  if (el('panel-tagger').hidden || el('subtab-editor').hidden) return;
  const paths = selectedPaths();
  if (!isSelectionCurrent(editorSubject)) { refreshFieldEditor(); return; }
  const fields = changed ? new Set() : null;
  if (fields) {
    for (const entry of changed) if (editorPaths.has(entry.path)) fields.add(entry.field);
    if (!fields.size) return;
  }
  const affectedRows = new Set();
  for (const input of el('fields-body').querySelectorAll('.field-input')) {
    const field = input.dataset.key, row = input.closest('.fe-row');
    if (!field || !row || (fields && !fields.has(field)) || (document.activeElement === input && stagedFields.has(field))) continue;
    const { value, dirty } = sharedFieldPresentation(paths, field);
    if (input.value !== (value ?? '')) {
      const caret = document.activeElement === input ? [input.selectionStart, input.selectionEnd] : null;
      input.value = value ?? '';
      if (caret && caret[0] !== null) input.setSelectionRange(caret[0], caret[1]);
    }
    input.classList.toggle('multiple', value === null);
    const placeholder = value === null ? (EDITOR_NUMERIC_KEYS.has(field) ? '—' : tr('editor.mixedValue')) : '';
    if (input.placeholder !== placeholder) input.placeholder = placeholder;
    if (value === null && EDITOR_NUMERIC_KEYS.has(field)) {
      const title = tr('editor.multipleValues');
      if (input.title !== title) input.title = title;
    }
    else input.removeAttribute('title');
    input.classList.toggle('dirty', dirty);
    const valid = validateFieldValue(field, input.value, paths).ok;
    input.classList.toggle('error', !valid);
    if (valid) input.removeAttribute('aria-invalid'); else input.setAttribute('aria-invalid', 'true');
    affectedRows.add(row);
    reflectFieldClear(input);
  }
  for (const row of affectedRows) {
    const inputs = [...row.querySelectorAll('.field-input')];
    for (const state of ['dirty', 'multiple', 'error']) {
      row.classList.toggle(state, inputs.some(node => node.classList.contains(state)));
    }
  }
  const compilation = el('editor-compilation');
  const compilationRow = compilation?.closest('.fe-compilation');
  const compilationKeys = compilationRow ? JSON.parse(compilationRow.dataset.compilationKeys || '[]') : [];
  if (compilation && compilationKeys.length && (!fields || compilationKeys.some(key => fields.has(key)))) {
    const values = paths.map(path => {
      const key = trackAt(path)?.compilation_field;
      return key ? /^(1|true|yes)$/i.test(currentFieldValue(path,key).trim()) : false;
    });
    const checked = values.length > 0 && values.every(Boolean);
    const mixed = values.some(Boolean) && !checked;
    if (compilation.checked !== checked) compilation.checked = checked;
    if (compilation.indeterminate !== mixed) compilation.indeterminate = mixed;
    compilationRow.classList.toggle('dirty', compilationKeys.some(key => fieldHasChanges(paths,key)));
    const label = compilationRow.querySelector('.fe-compilation-label');
    const title = compilationRow.dataset.supported !== 'true' ? tr('editor.compilationUnsupported') : mixed ? tr('editor.compilationMixed') : '';
    if (label && label.title !== title) label.title = title;
  }
  if (!fields || fields.has('artwork') || [...fields].some(field => field.startsWith('block:'))) hooks.refreshCoverWell();
}

// Keep raw drafts, focus and the opacity transition alive when only locks
// change. A new selection/content revision still gets a full, fresh render.
function reflectFieldLocks() {
  const remote = isRemoteWorkspaceActive();
  for (const row of el("fields-body").querySelectorAll(".fe-row")) {
    if (row.classList.contains('fe-compilation')) {
      const input = row.querySelector('input[type="checkbox"]');
      const keys = JSON.parse(row.dataset.compilationKeys);
      input.disabled = (remote && !remoteTaggingAvailable()) || row.dataset.supported !== 'true' || keys.some(isFieldLocked);
      row.classList.toggle('locked', keys.length > 0 && keys.some(isFieldLocked));
      const button = row.querySelector('.fe-lock');
      if (button) { reflectLockButton(button); button.disabled = remote && !remoteTaggingAvailable(); }
      continue;
    }
    const inputs = [...row.querySelectorAll(".field-input")];
    for (const input of inputs) {
      input.disabled = !editorPaths.size || isFieldLocked(input.dataset.key);
      input.readOnly = remote && !remoteTaggingAvailable();
      reflectFieldClear(input);
    }
    row.classList.toggle("locked", inputs.length > 0 && inputs.every(input => input.disabled));
    const button = row.querySelector(".fe-lock");
    if (button) { reflectLockButton(button); button.disabled = remote && !remoteTaggingAvailable(); }
  }
}

// Which tag block the values on show came out of, and what else the file
// carries (#47).
//
// Only worth a line when there is something to say, so it stays silent on the
// ordinary file with one block — which is nearly all of them — and speaks up
// exactly where the values can surprise you: a second block holds a second
// answer, and it is the one other software may be reading.
function renderTagBlocks(paths) {
  const line = el("fields-blocks");
  closeConvertPicker();
  if (paths.length === 0) {
    line.hidden = true;
    return;
  }
  // Counted per FILE, not per distinct wording: two files telling the same
  // story are two files, and a set of strings cannot say so.
  let files = 0;
  const wordings = new Map();
  // The blocks that could be stripped, keyed by kind so two files carrying the
  // same spare block offer one button, not two.
  const strippable = new Map();
  // The block the values come from. Conversion reads from it, so it has to be
  // the same kind across the selection or there is no single source to convert.
  const readKinds = new Set();
  for (const path of paths) {
    const blocks = trackAt(path)?.tag_blocks || [];
    if (blocks.length === 0) continue;
    const read = blocks.find((b) => b.read_from) || blocks[0];
    readKinds.add(read.kind);
    if (blocks.length < 2) continue;
    files++;
    const rest = blocks.filter((b) => b !== read);
    // The parts, not a sentence: the sentence is built from the catalogue at
    // render time, and the key is only here to tell one combination from
    // another (#50).
    wordings.set(`${read.label}|${rest.map((b) => b.label).join(",")}`, {
      read: read.label,
      rest: rest.map((b) => b.label),
    });
    for (const block of rest) {
      const entry = strippable.get(block.kind) || { label: block.label, files: 0 };
      entry.files++;
      strippable.set(block.kind, entry);
    }
  }
  if (readKinds.size === 0) {
    line.hidden = true;
    return;
  }
  line.hidden = false;
  if (!files) {
    // Nothing surprising to report, but the line is where converting lives, so
    // it states the plain fact instead of going silent. One block means the
    // values can't have come from anywhere else.
    const only = [...paths]
      .map((path) => (trackAt(path)?.tag_blocks || [])[0])
      .find(Boolean);
    line.textContent =
      readKinds.size === 1
        ? tr("blocks.carrying", { block: only.label })
        : tr("blocks.carryingEach");
  } else if (wordings.size === 1) {
    const only = [...wordings.values()][0];
    line.textContent =
      files === 1
        ? tr("blocks.readingOne", { read: only.read, rest: list(only.rest) })
        : tr("blocks.readingAll", { read: only.read, rest: list(only.rest), files });
  } else {
    line.textContent = tr("blocks.several", { files });
  }
  renderBlockStrippers(line, strippable);
  renderConvertButton(line, readKinds);
  renderFixEncodingButton(line);
}

// The format dialog is reachable from every tool, independently of the Editor.
function refreshTagFormats() { renderTagBlocks(selectedPaths()); }

// "Fix encoding" (#698), only with a code page chosen: without one nothing here
// reads as anything but what the standard says, so there is nothing to fix.
function renderFixEncodingButton(line) {
  if (!savedSettings.legacy_code_page) return;
  const button = createComponentElement("button");
  button.type = "button";
  button.className = "text-btn";
  button.textContent = tr("blocks.fixEncoding");
  button.title = tr("blocks.fixEncodingTitle");
  button.addEventListener("click", previewFixEncoding);
  line.append(" ", button);
}

async function remoteBlockRequest(command, paths, args = {}) {
  return Promise.all(captureRemoteTools(paths).map(async ({scope, paths}) => ({
    scope, paths,
    result:await scope.call('desktop.preview_mask', {command, paths, ...args}),
  })));
}

async function previewTagBlocks(command, paths, args = {}) {
  if (!isRemoteWorkspaceActive()) return {plan:await invoke(command, {paths, ...args})};
  const reviews = await remoteBlockRequest(command, paths, args);
  if (reviews.some(({result}) => typeof result.ssh_review !== 'string' || !result.ssh_review)) {
    throw new Error('Update the TAGnetic SSH helper to review tag format changes.');
  }
  const plans = reviews.map(({result}) => result);
  return {plan:{...plans[0], changes:plans.flatMap(plan => plan.changes)}, reviews};
}

async function stageBlockPreview({plan, reviews}, subject, remote, tool, args) {
  const current = () => isSelectionCurrent(subject) && currentRemoteSource() === remote;
  if (!current()) return false;
  if (remote) {
    const changed = reviews.filter(({result}) => result.changes.length);
    if (!remoteTaggingAvailable() || changed.some(({scope}) => !scope.isCurrent())) return false;
    await Promise.all(changed.map(({scope, paths, result}) =>
      scope.prepare(tool, {...args, paths, ssh_review:result.ssh_review})));
    return current();
  } else {
    setPreviewPlan(plan);
    setPreviewSource("blocks");
    hooks.renderPreview(previewPlan);
  }
  return true;
}

// Preview rewriting the selection's text in Unicode. The table already shows it
// as it will read, so the preview only says which files it touches. Undo puts
// the bytes back, so unlike a removal this needs no confirmation.
async function previewFixEncoding() {
  const subject = captureSelection();
  const remote = currentRemoteSource();
  if (!subject.paths.length) return;
  try {
    const preview = await previewTagBlocks("preview_fix_encoding", subject.paths);
    if (!isSelectionCurrent(subject) || currentRemoteSource() !== remote) return;
    const {plan} = preview;
    if (plan.changes.length === 0) {
      toast(tr("toast.blocks.nothingToFix"));
      return;
    }
    if (!await stageBlockPreview(preview, subject, remote, "draft.fix_encoding", {})) return;
    toast(
      tr("toast.previewingWhat", {
        what: planText(plan).toLowerCase(),
        files: tn("unit.file", plan.changes.length),
      })
    );
  } catch (e) {
    toast(String(e), true);
  }
}

// A "Remove <block>" button per spare block the selection carries (#47).
//
// Only the blocks the app is NOT reading from: stripping the one the values
// come from is emptying the file, which is what CLEAR TAGS is for, and offering
// it here beside "Reading ID3v2" would read as the opposite of what it does.
function renderBlockStrippers(line, strippable) {
  for (const [kind, { label, files }] of strippable) {
    const button = createComponentElement("button");
    button.type = "button";
    button.className = "text-btn";
    button.textContent = tr("blocks.remove", { block: label });
    button.title =
      files === 1
        ? tr("blocks.removeTitleOne", { block: label })
        : tr("blocks.removeTitleMany", { block: label, files: tn("unit.file", files) });
    button.addEventListener("click", () => previewRemoveTagBlock(kind, label));
    line.append(" ", button);
  }
}

// Preview stripping one tag block from the selection, through the normal
// preview/apply/undo path.
//
// Undo rebuilds the block from what it said rather than from its bytes, so for
// anything but ID3v1 a frame the model cannot express — a cue point, a rating —
// would not come back. That is worth a confirmation, not a footnote: the plan
// says which blocks are in that position and the dialog repeats it.
async function previewRemoveTagBlock(kind, label) {
  const subject = captureSelection();
  const remote = currentRemoteSource();
  const paths = subject.paths;
  if (paths.length === 0) {
    toast(tr("toast.blocks.selectFirst", { block: label }), true);
    return;
  }
  try {
    const preview = await previewTagBlocks("preview_remove_tag_block", paths, {kind});
    if (!isSelectionCurrent(subject) || currentRemoteSource() !== remote) return;
    const {plan} = preview;
    if (plan.changes.length === 0) {
      toast(tr("toast.blocks.noneCarry", { block: label }));
      return;
    }
    const inexact = plan.changes.some((change) =>
      (change.block_changes || []).some((block) => !block.exact)
    );
    if (inexact) {
      const ok = await confirmDialog(
        tr("blocks.removeConfirm", {
          block: label,
          files: tn("unit.file", plan.changes.length),
        }),
        tr("action.remove"),
        { danger: true }
      );
      if (!ok) return;
    }
    if (!await stageBlockPreview(preview, subject, remote, "draft.remove_block", {kind})) return;
    toast(tr("toast.blocks.previewRemoval", { block: label, files: tn("unit.file", plan.changes.length) }));
  } catch (e) {
    toast(String(e), true);
  }
}

// The "Convert…" affordance beside the block line (#205).
//
// Only when every selected file reads from the same kind of block: the
// conversion takes its values from that block, and a selection reading from two
// different ones has no single source. Offering it anyway would convert half
// the files from somewhere the user didn't look at.
function renderConvertButton(line, readKinds) {
  const button = createComponentElement("button");
  button.type = "button";
  button.className = "text-btn";
  button.textContent = tr("blocks.convert");
  if (readKinds.size > 1) {
    button.disabled = true;
    button.title = tr("blocks.differentKinds");
  } else {
    button.title = tr("blocks.convertTitle");
    button.addEventListener("click", () => openConvertPicker([...readKinds][0]));
  }
  line.append(" ", button);
}

let convertPickerRequest = 0;
function closeConvertPicker() {
  ++convertPickerRequest;
  const box = el("fields-blocks-convert");
  box.hidden = true;
  box.replaceChildren();
}

// Fetch the targets for the current selection and offer them. Asked for on
// demand rather than on every selection change: it reads each selected file,
// and making a row click pay for a menu nobody opened is what #184 was about.
async function openConvertPicker(from) {
  const subject = captureSelection();
  if (!subject.paths.length) return;
  const remote = currentRemoteSource();
  const request = ++convertPickerRequest;
  const current = () => request === convertPickerRequest && isSelectionCurrent(subject) && currentRemoteSource() === remote;
  const box = el("fields-blocks-convert");
  let targets;
  try {
    if (isRemoteWorkspaceActive()) {
      const [{result:first}, ...others] = await remoteBlockRequest('tag_block_targets', subject.paths);
      targets = {
        kinds:first.kinds.filter(({kind}) => others.every(({result}) => result.kinds.some(option => option.kind === kind))),
        revisions:first.revisions.filter(({kind}) => others.every(({result}) => result.revisions.some(option => option.kind === kind))),
      };
    } else {
      targets = await invoke("tag_block_targets", {paths:subject.paths});
    }
  } catch (e) {
    if (current()) toast(String(e), true);
    return;
  }
  if (!current()) return;
  if (!targets.kinds.length) {
    toast(tr("toast.blocks.noCommonKind"), true);
    return;
  }

  box.replaceChildren();
  box.hidden = false;
  const kindSelect = document.createElement("select");
  for (const { kind, label } of targets.kinds) {
    kindSelect.append(new Option(label, kind));
  }
  kindSelect.value = from;

  // The revision only means anything for ID3v2, so it appears with it and
  // disappears with it rather than sitting there greyed out.
  const revisionSelect = document.createElement("select");
  for (const { kind, label } of targets.revisions) {
    revisionSelect.append(new Option(`ID3v${label}`, kind));
  }
  revisionSelect.value = "id3v24";
  const syncRevision = () => {
    revisionSelect.hidden = kindSelect.value !== "id3v2";
  };
  kindSelect.addEventListener("change", syncRevision);
  syncRevision();

  const go = createComponentElement("button");
  go.type = "button";
  go.className = "text-btn";
  go.textContent = tr("action.preview");
  go.addEventListener("click", () => {
    if (current()) previewConvertTagBlock(from, kindSelect.value, revisionSelect.hidden ? null : revisionSelect.value);
  });
  const cancel = createComponentElement("button");
  cancel.type = "button";
  cancel.className = "text-btn";
  cancel.textContent = tr("action.cancel");
  cancel.addEventListener("click", closeConvertPicker);

  const label = document.createElement("span");
  label.className = "muted";
  label.textContent = tr("blocks.writeAs");
  box.append(label, kindSelect, revisionSelect, go, cancel);
}

// A storage key as the field editor writes it. A custom field is named the way
// the file spells it, and a key with no row of its own is shown as it comes —
// better a raw key in the warning than a field silently left out of it.
function fieldLabel(key) {
  if (key.startsWith("custom:")) {
    const name = key.slice(7);
    return customLabel(name) || name;
  }
  return catalogueLabel(key);
}

// Preview a conversion, through the normal preview/apply/undo path.
//
// The confirmation is the point of this whole flow: the target block may have
// no room for a field the source held, and that is a loss the user has to see
// BEFORE it is staged, not discover afterwards in the diff. The backend works
// out what would go, per file, by putting the values through the conversion in
// memory — so the list is what will actually happen, not a guess.
async function previewConvertTagBlock(from, to, revision) {
  const subject = captureSelection();
  const remote = currentRemoteSource();
  const paths = subject.paths;
  try {
    const args = {from, to, revision};
    const preview = await previewTagBlocks("preview_convert_tag_block", paths, args);
    if (!isSelectionCurrent(subject) || currentRemoteSource() !== remote) return;
    const {plan} = preview;
    if (plan.changes.length === 0) {
      toast(tr("toast.blocks.noneCarryThat"));
      return;
    }
    // Switching an ID3v2 block between 2.3 and 2.4 restamps the header and
    // keeps every frame, so there is nothing to warn about. Every other
    // conversion REBUILDS the target block out of the values the app can see,
    // and what it cannot see — cue points, ratings, player-specific frames —
    // does not survive that. The computed list below names what is certainly
    // lost; the sentence covers what cannot be listed.
    const revisionOnly = from === to && to === "id3v2";
    if (!revisionOnly) {
      const lostFields = new Set();
      let lostPictures = 0;
      for (const change of plan.changes) {
        for (const block of change.block_changes || []) {
          for (const field of block.lost_fields || []) lostFields.add(field);
          lostPictures += block.lost_pictures || 0;
        }
      }
      const parts = [];
      if (lostFields.size) parts.push([...lostFields].map(fieldLabel).sort().join(", "));
      if (lostPictures) parts.push(tn("unit.embeddedImage", lostPictures));
      const drops = parts.length ? " " + tr("blocks.noRoomFor", { what: list(parts) }) : "";
      // Whether every block this touches can be put back exactly. An ID3v2
      // block is journaled as bytes (#206), so undo restores it frame for
      // frame; anything else is rebuilt from what the app can read, and what it
      // cannot read is gone for good. The two are different promises and the
      // dialog should not make the wrong one.
      const undoable = plan.changes.every((change) =>
        (change.block_changes || []).every((block) => block.exact)
      );
      const ok = await confirmDialog(
        tr("blocks.convertConfirm", {
          drops,
          undo: tr(undoable ? "blocks.convertUndoable" : "blocks.convertNotUndoable"),
          files: tn("unit.file", plan.changes.length),
        }),
        tr("action.convert")
      );
      if (!ok) return;
    }
    closeConvertPicker();
    if (!await stageBlockPreview(preview, subject, remote, "draft.convert_block", args)) return;
    toast(
      tr("toast.previewingWhat", {
        what: planText(plan).toLowerCase(),
        files: tn("unit.file", plan.changes.length),
      })
    );
  } catch (e) {
    toast(String(e), true);
  }
}

// Everyday fields live in Core; the remaining fields and existing custom
// metadata live together in More tags.
const EDITOR_CORE_KEYS = ["artist", "title", "album", "albumartist", "track", "tracktotal", "disc", "disctotal", "year", "genre", "comment", "bpm", "key"];
// Core follows the tagging workflow: compact number pairs, identity fields,
// paired short fields, then multiline comment. Long fields keep a fixed rail.
const EDITOR_CORE_LAYOUT = [
  { duo: [
    { pair: ["track", "tracktotal"], key: "track" },
    { pair: ["disc", "disctotal"], key: "disc" },
  ] },
  { key: "title" },
  { key: "artist" },
  { key: "album" },
  { key: "albumartist" },
  { yearOptions: true },
  { key: "genre" },
  { key: "comment" },
  { inline: ["bpm", "key"] },
];
// Numeric/typed fields get a narrow right-aligned input and inline validation
// mirroring the backend's is_writable_value rule, so a bad value shows as an
// error as you type instead of only being rejected at apply.
const EDITOR_NUMERIC_KEYS = new Set(["track", "tracktotal", "disc", "disctotal", "bpm", "year"]);
// Whether each collapsible group is folded; persists across re-renders in a
// session. Core is open by default; More tags starts folded
// so the everyday form isn't buried under technical noise (#136).
const editorGroupCollapsed = { standard: true };

// A vinyl position as a track or disc number (#641), the backend's
// is_vinyl_position: one or two letters with up to three digits ("A", "B2",
// "Aa1"), or up to three digits with one letter ("12a").
const VINYL_POSITION = /^(?:[A-Za-z]{1,2}\d{0,3}|\d{1,3}[A-Za-z])$/;
// The files that store track and disc numbers as integers, so a vinyl
// position has nowhere to go there: MP4, by the backend's extensions for it.
const INTEGER_NUMBER_FILE = /\.(?:mp4|m4[abprv]|3gp)$/i;

// Validate a hand-typed value the same way the backend does (empty always OK —
// it clears the field). Returns { ok, hint } — hint is the rule shown on focus.
// `paths` are the files the value goes to, for the one rule that depends on
// the format.
function validateFieldValue(key, value, paths = []) {
  if (!EDITOR_NUMERIC_KEYS.has(key)) return { ok: true, hint: "" };
  const v = value.trim();
  if (key === "year") {
    const year = v.split("-")[0];
    return { ok: v === "" || /^\d{4}$/.test(year), hint: tr("editor.hintYear") };
  }
  if (key === "bpm") {
    return { ok: v === "" || /^\d+(\.\d+)?$/.test(v), hint: tr("editor.hintNumbers") };
  }
  // track / disc — a plain integer, or a vinyl position where the file keeps
  // the number as text.
  if (
    (key === "track" || key === "disc") &&
    VINYL_POSITION.test(v) &&
    !paths.some((path) => INTEGER_NUMBER_FILE.test(path))
  ) {
    return { ok: true, hint: tr("editor.hintNumbers") };
  }
  // tracktotal, and the rest — a plain integer.
  return { ok: v === "" || /^\d+$/.test(v), hint: tr("editor.hintNumbers") };
}

function renderFieldEditor(paths) {
  const body = el("fields-body");

  // Well-known fields plus any custom keys present anywhere in the selection —
  // both on disk and among pending edits, so a custom field staged a moment ago
  // is still listed when the dialog is reopened.
  const customs = new Set();
  for (const path of paths) {
    const track = trackAt(path);
    if (track) {
      for (const key of Object.keys(track.tags)) {
        if (key.startsWith("custom:")) customs.add(key);
      }
    }
    const pending = edits.get(path);
    if (pending) {
      for (const key of pending.keys()) {
        if (key.startsWith("custom:")) customs.add(key);
      }
    }
  }

  const coreRows = EDITOR_CORE_LAYOUT.map((r) =>
    r.duo
      ? { duo: r.duo.map((d) => ({ ...d, label: catalogueLabel(d.key) })) }
      : r.yearOptions ? r
      : r.inline ? { inline: r.inline.map(key => ({ key, label: catalogueLabel(key) })) }
      : { key: r.key, label: catalogueLabel(r.key) }
  );

  // Standard = the known extended fields, plus any custom keys we can name
  // (promoted, appended after the curated ones and sorted by label). The raw
  // rest — technical frames with no friendly name — follow inside More tags.
  const standardRows = EXTENDED_FIELDS.filter(([key]) => !EDITOR_CORE_KEYS.includes(key)).map(
    ([key]) => ({ key, label: catalogueLabel(key) })
  );
  const promoted = [];
  const advancedRows = [];
  const compilationKeys = new Set(paths.map(path => trackAt(path)?.compilation_field).filter(Boolean));
  for (const key of [...customs].sort()) {
    if (compilationKeys.has(key)) continue; // the dedicated flag already edits this native field
    const raw = key.slice("custom:".length);
    const friendly = customLabel(raw.toUpperCase());
    if (friendly) promoted.push({ key, label: friendly });
    else advancedRows.push({ key, label: raw });
  }
  promoted.sort((a, b) => a.label.localeCompare(b.label));
  // Pair the two compact identifiers; every other extended/custom field keeps
  // its full row and original relative order.
  const catalogue = standardRows.find(row => row.key === "catalognumber");
  const isrc = standardRows.find(row => row.key === "isrc");
  if (catalogue && isrc) {
    standardRows.splice(standardRows.indexOf(catalogue), 1, { inline: [catalogue, isrc] });
    standardRows.splice(standardRows.indexOf(isrc), 1);
  }
  standardRows.push(...promoted, ...advancedRows);

  const groups = [['core', coreRows], ['standard', standardRows]];
  const retained = new Set();
  for (const [index, [kind, rows]] of groups.entries()) {
    let group = body.querySelector(`.fe-group[data-group="${kind}"]`);
    if (!group) group = fieldGroup(tr(`editor.group.${kind}`), rows, paths, kind);
    else reconcileFieldRows(group.querySelector('.fe-grid'), rows, paths);
    retained.add(group);
    if (body.children[index] !== group) body.insertBefore(group, body.children[index] || null);
  }
  for (const group of [...body.children]) if (!retained.has(group)) group.remove();
}

// Different files can expose an extra custom tag without replacing the core
// form. Reuse rows by their field identities; listeners read the current scope.
function reconcileFieldRows(grid, rows, paths) {
  const existing = new Map([...grid.children].map(row => [row.dataset.editorRow, row]));
  const retained = new Set();
  for (const [index, r] of rows.entries()) {
    const compilation = r.yearOptions ? JSON.stringify([paths.every(path => !!trackAt(path)?.compilation_field), [...new Set(paths.map(path => trackAt(path)?.compilation_field))].sort()]) : '';
    const key = r.yearOptions ? `year:${compilation}` : r.inline ? `inline:${r.inline.map(field => field.key).join(',')}` : r.duo ? `duo:${r.duo.flatMap(pair => pair.pair).join(',')}` : r.key;
    let row = existing.get(key);
    if (!row) {
      if (r.yearOptions) {
        row = document.createElement('div'); row.className = 'fe-year-options';
        row.append(fieldRow('year', catalogueLabel('year'), paths), compilationRow(paths));
      } else if (r.inline) {
        row = document.createElement('div'); row.className = 'fe-inline-fields';
        for (const field of r.inline) row.append(fieldRow(field.key, field.label, paths));
      } else row = r.duo ? fieldDuoRow(r.duo, paths) : fieldRow(r.key, r.label, paths);
      row.dataset.editorRow = key;
    }
    retained.add(row);
    if (grid.children[index] !== row) grid.insertBefore(row, grid.children[index] || null);
  }
  for (const row of [...grid.children]) if (!retained.has(row)) row.remove();
}

// All groups fold in place. Their session preferences are independent of the
// selected files; drafts remain tied to editorPaths in refreshFieldEditor.
function fieldGroup(title, rows, paths, kind) {
  const collapsible = kind !== 'core';
  const collapsed = collapsible && editorGroupCollapsed[kind];

  const group = document.createElement("div");
  group.className = "fe-group" + (collapsible ? " collapsible" : "");
  group.dataset.group = kind;
  if (collapsed) group.classList.add("collapsed");

  const head = collapsible ? createComponentElement("button") : document.createElement('div');
  head.className = "fe-group-head";
  head.textContent = title;
  head.type = "button";
  head.setAttribute("aria-expanded", String(!collapsed));
  head.setAttribute("aria-controls", `editor-group-${kind}`);
  const caret = document.createElement("span");
  caret.className = "fe-group-caret";
  caret.setAttribute("aria-hidden", "true");
  caret.innerHTML = ico("caret-down");
  head.append(caret);
  if (collapsible) group.appendChild(head);

  const grid = document.createElement("div");
  grid.className = "fe-grid";
  grid.id = `editor-group-${kind}`;
  grid.inert = collapsed;
  reconcileFieldRows(grid, rows, paths);
  if (!collapsible) { group.appendChild(grid); return group; }
  const content = document.createElement('div');
  content.className = 'fe-disclosure-content';
  content.hidden = collapsed;
  content.appendChild(grid);
  group.appendChild(content);
  let animation = null;
  head.addEventListener("click", () => {
    const next = !editorGroupCollapsed[kind];
    editorGroupCollapsed[kind] = next;
    const height = content.getBoundingClientRect().height;
    const opacity = getComputedStyle(content).opacity;
    animation?.cancel();
    group.classList.toggle("collapsed", next);
    head.setAttribute("aria-expanded", String(!next));
    grid.inert = next;
    content.hidden = false;
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) {
      content.hidden = next;
      animation = null;
      return;
    }
    const current = content.animate([
      { height: `${height}px`, opacity: height ? opacity : 0 },
      { height: `${next ? 0 : content.scrollHeight}px`, opacity: next ? 0 : 1 },
    ], { duration: next ? 180 : 240, easing: 'cubic-bezier(.2,.8,.2,1)', fill: 'both' });
    animation = current;
    current.onfinish = () => {
      if (animation !== current) return;
      content.hidden = next;
      animation = null;
      current.cancel();
    };
  });
  return group;
}

function compilationRow(paths) {
  const row = document.createElement('div');
  row.className = 'fe-row fe-compilation';
  const byField = new Map();
  let supported = paths.length > 0;
  const values = [];
  for (const path of paths) {
    const field = trackAt(path)?.compilation_field;
    if (!field) { supported = false; continue; }
    if (!byField.has(field)) byField.set(field, []);
    byField.get(field).push(path);
    values.push(/^(1|true|yes)$/i.test(currentFieldValue(path, field).trim()));
  }
  const keys = [...byField.keys()];
  row.dataset.compilationKeys = JSON.stringify(keys);
  row.dataset.supported = String(supported);
  const marker = document.createElement('span'); marker.className = 'fe-marker';
  const label = document.createElement('label'); label.className = 'fe-compilation-label';
  const input = createComponentElement('input', { type: 'checkbox' });
  input.id = 'editor-compilation';
  input.checked = values.length > 0 && values.every(Boolean);
  input.indeterminate = values.some(Boolean) && !values.every(Boolean);
  input.disabled = !supported || keys.some(isFieldLocked);
  label.htmlFor = input.id;
  label.title = !supported ? tr('editor.compilationUnsupported') : input.indeterminate ? tr('editor.compilationMixed') : '';
  label.append(input, document.createTextNode(tr('editor.compilation')));
  input.addEventListener('change', () => {
    if (input.disabled) return;
    input.indeterminate = false;
    const checked = input.checked;
    label.title = '';
    const currentFields = new Map();
    for (const path of selectedPaths()) {
      const field = trackAt(path)?.compilation_field;
      if (!field) continue;
      if (!currentFields.has(field)) currentFields.set(field, []);
      currentFields.get(field).push(path);
    }
    for (const [field, targets] of currentFields) {
      const grouped = new Map();
      for (const path of targets) {
        const base = importedValue(path, field) ?? trackAt(path)?.tags?.[field] ?? '';
        // Absent, 0, false and no are all off. Restore the original spelling
        // (also yes/true for on), rather than staging a new canonical value.
        const value = /^(1|true|yes)$/i.test(base.trim()) === checked ? base : checked ? '1' : '0';
        if (!grouped.has(value)) grouped.set(value, []);
        grouped.get(value).push(path);
      }
      for (const [value, paths] of grouped) recordLiveField(paths, field, value);
      if (targets.some(path => edits.get(path)?.has(field))) stagedFields.set(field, checked ? '1' : '0');
      else stagedFields.delete(field);
    }
    row.classList.toggle('dirty', [...currentFields].some(([field, targets]) => fieldHasChanges(targets, field)));
  });
  row.append(marker, label);
  if (keys.length) row.append(lockButton(keys, tr('editor.compilation'), refreshFieldEditor));
  return row;
}

function sharedFieldPresentation(paths, key) {
  if (!paths.length) return { value: '', dirty: false };
  const first = workingField(paths[0], key);
  let mixed = false, dirty = first.dirty;
  for (let i = 1; i < paths.length && !(mixed && dirty); i++) {
    const field = workingField(paths[i], key);
    mixed ||= field.value !== first.value;
    dirty ||= field.dirty;
  }
  return { value: mixed ? null : first.value, dirty };
}

function sharedFieldValue(paths, key) {
  if (!paths.length) return '';
  const first = currentFieldValue(paths[0], key);
  for (let i = 1; i < paths.length; i++) if (currentFieldValue(paths[i], key) !== first) return null;
  return first;
}

function restoreDraft(input, row, key) {
  if (!stagedFields.has(key)) return;
  input.value = stagedFields.get(key);
  input.classList.remove("multiple");
  input.placeholder = "";
  input.removeAttribute("title");
  row.classList.remove("multiple");
  input.classList.add("dirty");
  row.classList.add("dirty");
}

// Dirty styling follows the actual proposal, including reverts to saved data.
function fieldHasChanges(paths, key) {
  return paths.some(path => currentFieldValue(path, key) !== (trackAt(path)?.tags?.[key] ?? ''));
}
function reflectInputDraft(input, row, key, paths) {
  if (!paths.some(path => edits.get(path)?.has(key))) stagedFields.delete(key);
  input.classList.toggle('dirty', fieldHasChanges(paths, key));
  row.classList.toggle('dirty', [...row.querySelectorAll('.field-input')].some(node => node.classList.contains('dirty')));
}

// Clearing mixed values is an explicit edit, not an untouched empty input.
// Reuse the input staging/validation path so Apply, Discard and locks agree.
const fieldClearUpdates = new WeakMap();
function reflectFieldClear(input) { fieldClearUpdates.get(input)?.(); }
function fieldClear(input, label, host) {
  const button = createComponentElement('button');
  button.type = 'button';
  button.id = `${input.id}-clear`;
  button.className = 'fe-clear';
  button.setAttribute('aria-label', tr('editor.clearField', { field: label }));
  button.title = tr('editor.clearFieldTitle', { field: label });
  button.innerHTML = ico('close');
  const reflect = () => {
    button.disabled = input.disabled || input.readOnly;
    button.hidden = button.disabled || (!input.value && !input.classList.contains('multiple'));
  };
  fieldClearUpdates.set(input, reflect);
  input.addEventListener('input', reflect);
  const clear = () => {
    if (input.disabled || input.readOnly) return;
    input.value = '';
    input.dispatchEvent(new CustomEvent('input', { bubbles: true, detail: { clearField: true } }));
    input.focus({ preventScroll: true });
  };
  button.addEventListener('pointerdown', event => event.preventDefault());
  button.addEventListener('click', clear);
  input.addEventListener('keydown', event => {
    if (!event.isComposing && !event.altKey && !event.ctrlKey && !event.metaKey &&
        (event.key === 'Backspace' || event.key === 'Delete') &&
        !input.value && input.classList.contains('multiple') && !input.disabled && !input.readOnly) {
      event.preventDefault();
      clear();
    }
  });
  host.append(button);
  reflect();
}

function fieldRow(key, label, paths) {
  const shared = sharedFieldValue(paths, key);
  const numeric = EDITOR_NUMERIC_KEYS.has(key);

  const row = document.createElement("div");
  row.className = "fe-row";

  const marker = document.createElement("span");
  marker.className = "fe-marker";

  const labelCell = document.createElement("label");
  labelCell.className = "fe-label";
  labelCell.textContent = label;
  labelCell.title = label; // full name on hover — labels wrap, never truncate (#136)

  const cell = document.createElement("span");
  cell.className = "fe-cell" + (numeric ? " num" : "");

  const input = createComponentElement(key === "comment" ? "textarea" : "input");
  if (key !== "comment") input.type = "text";
  else { input.rows = 3; row.classList.add("fe-comment"); }
  input.className = "field-input" + (numeric ? " num" : "");
  input.dataset.key = key;
  input.id = `editor-field-${encodeURIComponent(key)}`;
  labelCell.htmlFor = input.id;
  input.spellcheck = false;
  if (numeric) input.inputMode = "numeric";
  // A locked field cannot be typed into here either (#48). The backend is what
  // refuses the change; this is so the refusal is visible before the typing
  // rather than after it, as an edit that quietly failed to stage.
  if (isFieldLocked(key)) {
    row.classList.add("locked");
    input.disabled = true;
  }
  if (shared === null) {
    row.classList.add("multiple");
    input.classList.add("multiple");
    input.placeholder = numeric ? '—' : tr("editor.mixedValue");
    if (numeric) input.title = tr("editor.multipleValues");
  } else {
    input.value = shared;
    input.placeholder = '';
  }

  const hint = document.createElement("span");
  hint.className = "fe-hint";

  // Reflect the field's state (dirty / error) on the row and input.
  const reflect = () => {
    const { ok } = validateFieldValue(key, input.value, selectedPaths());
    row.classList.toggle("error", !ok);
    input.classList.toggle("error", !ok);
    if (!ok) input.setAttribute("aria-invalid", "true");
    else input.removeAttribute("aria-invalid");
  };

  input.addEventListener("input", () => {
    const paths = selectedPaths();
    stagedFields.set(key, input.value);
    row.classList.remove("multiple");
    input.classList.remove("multiple");
    input.placeholder = "";
    input.removeAttribute("title");
    row.classList.add("dirty");
    input.classList.add("dirty");
    reflect();
    recordLiveField(paths, key, input.value, validateFieldValue(key, input.value, paths).ok);
    reflectInputDraft(input, row, key, paths);
  });

  // A pre-filled value that's already invalid (rare — the backend guards it)
  // should show its error state on first render too.
  restoreDraft(input, row, key);
  if (shared || stagedFields.has(key)) reflect();
  if (!paths.length) input.disabled = true;
  if (numeric) numericEntry(input, key);

  cell.append(input, hint);
  if (key === "genre") attachGenrePicker(input,
    // Suggestions come from saved library values. Including this pending draft
    // would offer an unfinished token ahead of its completion (Ho before House).
    () => tracks.map(track => track.tags?.genre ?? ""),
    () => savedSettings?.multi_value_separator ?? "; ");
  fieldClear(input, label, cell);
  row.append(marker, labelCell, cell, lockButton([key], label, refreshFieldEditor));
  return row;
}

// A row of one or more "number / total" pairs on a single line, e.g.
// "Track [n] / [total]   Disc [n] / [total]" (#136). Each pair has a label
// above its inputs. Each sub-input
// stages and validates its own key; the row's dirty/error marker reflects any
// half — recomputed across every input so fixing one can't clear another's error.
function fieldDuoRow(pairs, paths) {
  const row = document.createElement("div");
  row.className = "fe-row duo";

  const marker = document.createElement("span");
  marker.className = "fe-marker";

  const value = document.createElement("span");
  value.className = "fe-duo";

  const inputs = [];
  const reflectRow = () => {
    let anyError = false;
    for (const inp of inputs) {
      const { ok } = validateFieldValue(inp.dataset.key, inp.value, selectedPaths());
      inp.classList.toggle("error", !ok);
      if (!ok) inp.setAttribute("aria-invalid", "true");
      else inp.removeAttribute("aria-invalid");
      anyError = anyError || !ok;
    }
    row.classList.toggle("error", anyError);
  };

  const makeSub = (key, aria) => {
    const shared = sharedFieldValue(paths, key);
    const input = createComponentElement("input");
    input.type = "text";
    input.className = "field-input num";
    input.dataset.key = key;
    input.id = `editor-field-${encodeURIComponent(key)}`;
    input.spellcheck = false;
    input.inputMode = "numeric";
    input.setAttribute("aria-label", aria);
    if (shared === null) {
      input.classList.add("multiple");
      input.placeholder = '—';
      input.title = tr("editor.multipleValues");
    } else {
      input.value = shared;
      input.placeholder = '';
    }
    if (!paths.length || isFieldLocked(key)) input.disabled = true;
    input.addEventListener("input", () => {
      const paths = selectedPaths();
      stagedFields.set(key, input.value);
      input.classList.remove("multiple");
      input.placeholder = "";
      input.removeAttribute("title");
      input.classList.add("dirty");
      row.classList.add("dirty");
      reflectRow();
      recordLiveField(paths, key, input.value, validateFieldValue(key, input.value, paths).ok);
      reflectInputDraft(input, row, key, paths);
    });
    restoreDraft(input, row, key);
    numericEntry(input, key);
    inputs.push(input);
    const shell = document.createElement("span");
    shell.className = "fe-number";
    shell.append(input);
    fieldClear(input, aria, shell);
    return shell;
  };

  pairs.forEach((p) => {
    const unit = document.createElement("span");
    unit.className = "fe-duo-unit";
    const inlineLabel = document.createElement("label");
    inlineLabel.className = "fe-duo-label";
    inlineLabel.htmlFor = `editor-field-${encodeURIComponent(p.pair[0])}`;
    inlineLabel.textContent = p.label;
    unit.append(inlineLabel);
    const group = document.createElement("span");
    group.className = "fe-pair";
    const sep = document.createElement("span");
    sep.className = "fe-pair-sep";
    sep.textContent = "/";
    group.append(
      makeSub(p.pair[0], tr("editor.pairNumber", { field: p.label })),
      sep,
      makeSub(p.pair[1], tr("editor.pairTotal", { field: p.label })),
    );
    unit.append(group);
    value.append(unit);
  });

  reflectRow(); // surface a pre-filled invalid value on first render (rare)
  // One lock for the number/total pair, aligned with the other field locks.
  // Track and Disc share one row and the existing grouped lock semantics.
  const keys = pairs.flatMap((p) => p.pair);
  const label = pairs.map((p) => p.label).join(" / ");
  if (keys.every((key) => isFieldLocked(key))) row.classList.add("locked");
  row.append(marker, value, lockButton(keys, label, refreshFieldEditor));
  return row;
}

// Push the staged fields into the shared pending-edits buffer for every
// selected file, then preview them alongside any other pending edits.
// Reject non-numeric entry before it reaches staging. Existing on-disk values
// remain readable until the user explicitly replaces them.
function numericEntry(input, key) {
  const valid = value => (key === 'bpm' ? /^(?:\d+(?:\.\d*)?)?$/ : /^\d*$/).test(value);
  let accepted = input.value;
  input.addEventListener('beforeinput', event => {
    if (event.isComposing || event.data == null || !event.inputType.startsWith('insert')) return;
    const next = input.value.slice(0, input.selectionStart) + event.data + input.value.slice(input.selectionEnd);
    if (!valid(next)) event.preventDefault();
  });
  input.addEventListener('input', event => {
    if (event.isComposing) return;
    if (!valid(input.value)) { input.value = accepted; event.stopImmediatePropagation(); }
    else accepted = input.value;
  }, true);
}

async function applyFieldEditor() {
  // Compatibility entry point for tools that formerly staged the Editor.
  liveInputChanged();
  await hooks.previewEdits();
}

export {
  previewRemoveTagBlock,
  currentFieldValue,
  hasEditorDraft,
  resetFieldEditor,
  refreshFieldEditor,
  refreshSharedStagedFields,
  refreshTagFormats,
  validateFieldValue,
  applyFieldEditor,
};

document.addEventListener('tagrex:working-fields', event => refreshSharedStagedFields(event.detail));
