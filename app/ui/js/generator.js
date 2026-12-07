import { isRemoteWorkspaceActive, prepareRemoteDraft } from './workspace-source.js';
import { createTransformationWorkbench } from './transformation-workbench.js';
import { nativeLiveFields, nativeRecompute, hasLiveInputs, hasStructuralLiveInputs, isLiveImportBusy, liveInputs, liveInputRevision, hasInvalidLiveFields, hasInvalidPreview, optimisticLivePlan } from "./live-preview.js";
// The GENERATOR mode (#143 split it out of app.js).
//
// Everything that mass-produces values for the selection: the transformation
// rule chain (#34), auto-numbering (#39) and the vinyl side -> disc mapping
// (#105). The chain itself and the named action groups behind it (#57) are a
// component shared with TAGGER › FROM NAME (#144) and live in chain.js;
// what stays here is this panel's instance of it and how the panel runs it.
//
// "How the panel runs it" has two cases since #142. With nothing staged the
// chain reads the files. With a plan staged it reads THE PLAN — the values it
// proposes — and gives back a revised plan, so producing values and cleaning
// them up stay one Apply and one undo entry instead of two.
import { el, escapeHtml, toast } from "./dom.js";
import { t, tn } from "./i18n.js";
import { invoke } from "./invoke.js";
import { hooks } from "./hooks.js";
import { createPresetChecklist, renderAllGroupsMenus } from "./chain.js";
import { onPresetsChanged } from "./presets.js";
import { currentFieldValue } from "./editor.js";
import { groupKeyOf } from "./grouping.js";
import { automaticStageScope } from './shared-stage.js';
import { parseVinylPosition } from "./vinyl.js";
import { lockedFieldKeys } from "./locks.js";
import {
  currentMode,
  groupBy,
  edits,
  previewPlan,
  previewInputPlan,
  sharedStagingEnabled,
  selectedPaths,
  setPreviewPlan,
  setPreviewSource,
  tracks,
  trackAt,
} from "./state.js";
import {
  activeRuleCount,
  isPresetActive,
  notifyChainChanged,
  onChainChanged,
  presetAppliesTo,
  presetRuleCount,
  presetsFor,
  renameActivePreset,
  setPresetActive,
} from "./chains.js";

// ---- transformations (#34) ----
// This panel runs the ticked presets (#392) over the selection — all of their
// rules, tags and file names alike, since its own button is the whole point.
// The presets themselves are made in the preset editor (#391).

// Automatic previews own exactly the plan object they produced. A manual
// import/rename/tag preview can replace it at any time; a late response must
// never replace that newer work. Each run reads the files, not its last output,
// so toggling a non-idempotent preset is a true A/B comparison.
let automaticPlan = null;
let sharedRenderedPlan = null;
let automaticFieldScope = [];
let automaticTimer = null;
let automaticVersion = 0;
let automaticPaused = false;
let automaticBlocked = false;
let automaticKey = null;
let dismissedKey = null;
let modelTracks = null;
let modelRevision = 0;
let automaticBusy = false;
let automaticPainting = false;
let automaticFailed = false;
let automaticInFlight = false;
let automaticQueuedRun = null;
let nativeScopeSession = null, nativeScopeKey = null, nativeGroupKey = null, nativeDismissed = null;
const nativeTransformPaths = new Set();
const nativeDerivedFields = new Map();
let nativeTransformPathsHydrated = false;
const fullPlanContexts = new Set();
export function setNativeStageSession(session, derivedFields = null, changes = []) {
  if(session && session!==nativeScopeSession){nativeScopeSession=session;nativeScopeKey=null;nativeGroupKey=null;nativeDismissed=null;nativeTransformPaths.clear();nativeDerivedFields.clear();fullPlanContexts.clear();}
  // A webview reload can retain the native stage. Restore the human scope
  // once from its full snapshot so switching presets off also retires earlier
  // selections, including fields derived before this webview was mounted.
  if(derivedFields){nativeDerivedFields.clear();for(const entry of derivedFields)nativeDerivedFields.set(entry.path+'\0'+entry.field,entry);}
  for(const entry of changes){const key=entry.path+'\0'+entry.field;if(entry.derived)nativeDerivedFields.set(key,{path:entry.path,field:entry.field});else if(entry.derived===false)nativeDerivedFields.delete(key);}
  if (!nativeRecompute) {
    nativeTransformPathsHydrated = false;
  } else if (derivedFields || !nativeTransformPathsHydrated) {
    for (const entry of nativeDerivedFields.values()) nativeTransformPaths.add(entry.path);
    nativeTransformPathsHydrated = true;
  } else {
    // Earlier paths remain eligible when presets are switched off. A scalar
    // acknowledgement only needs to add newly derived paths that survived it.
    for (const entry of changes) {
      if (entry.derived && nativeDerivedFields.has(entry.path + '\0' + entry.field)) {
        nativeTransformPaths.add(entry.path);
      }
    }
  }
}
export function isNativeTransformedTag(path, field) {
  return nativeDerivedFields.has(path + '\0' + field);
}
function tagOnlyGroups(groups) {
  return groups.every(group => group.rules.every(rule => rule.enabled === false || !['filename','fileext'].includes(rule.scope ?? group.scope)));
}
function scheduleNativeRecompute() {
  const groups=presetsFor(chainContext(),{allScopes:true});
  if (!tagOnlyGroups(groups)){
    fullPlanContexts.add(chainContext());
    automaticFieldScope=[...new Map([...automaticFieldScope,...nativeDerivedFields.values()].map(entry=>[entry.path+'\0'+entry.field,entry])).values()];
  }
  if (fullPlanContexts.has(chainContext()) || isLiveImportBusy()) return false;
  if (!groups.length && !nativeTransformPaths.size) return false;
  const snapshot=automaticSnapshot();
  const groupKey=JSON.stringify([chainContext(),groups,lockedFieldKeys()]);
  if(nativeDismissed?.revision===liveInputRevision() && nativeDismissed.groups===groupKey)return true;
  nativeDismissed=null;
  const paths=new Set(snapshot.paths);
  if(groupKey!==nativeGroupKey)for(const path of nativeTransformPaths)if(trackAt(path))paths.add(path);
  const scope=[...paths];
  const key=JSON.stringify([groupKey,scope,modelRevision,liveInputRevision()]);
  if(key===nativeScopeKey)return true;
  nativeScopeKey=key;nativeGroupKey=groupKey;
  if(!scope.length)return true;
  if(groups.length)for(const path of scope)nativeTransformPaths.add(path);
  document.dispatchEvent(new CustomEvent('tagrex:native-recompute',{detail:{entries:snapshot.input.edits.filter(entry=>paths.has(entry.path)),options:{recompute:true,groups,paths:scope}}}));
  return true;
}

function isAutomaticTransformPreview(plan = previewPlan) {
  return !!plan && (plan === sharedRenderedPlan || (!!automaticPlan && (plan === automaticPlan || (plan === previewPlan && previewInputPlan === automaticPlan))));
}

// A native shared-stage refresh changes only the rendered plan object. Keep
// the existing automatic human-input pipeline attached to that actual stage.
function adoptSharedPreview(plan, humanPlan, automatic = false) {
  sharedRenderedPlan = automatic ? plan : null;
  if (automatic || !plan) automaticPlan = humanPlan;
}

function isAutomaticTransformRefresh() {
  return automaticPainting;
}

function paintAutomaticPlan(plan) {
  automaticPainting = true;
  try { hooks.renderPreview(plan); }
  finally { automaticPainting = false; }
}

function automaticTransformScope() {
  // Request-local only: plans and live inputs can mutate between events.
  const planInvalid = hasInvalidPreview(previewPlan);
  return {
    enabled: presetsFor(chainContext(), { allScopes: true }).length > 0,
    busy: automaticBusy || isLiveImportBusy(),
    blocked: automaticBlocked,
    failed: automaticFailed,
    dismissed: automaticKey !== null && automaticKey === dismissedKey,
    changes: isAutomaticTransformPreview() ? previewPlan.changes.length : 0,
    planInvalid,
    invalid: hasInvalidLiveFields(lockedFieldKeys()) || planInvalid,
  };
}

function announceAutomaticScope() {
  document.dispatchEvent(new CustomEvent('tagrex:transform-scope'));
}

function automaticSnapshot() {
  if (modelTracks !== tracks) {
    modelTracks = tracks;
    modelRevision++;
  }
  const context = chainContext();
  const paths = selectedPaths();
  const groups = presetsFor(context, { allScopes: true });
  const input = liveInputs();
  const scope = groups.length ? [...new Set([...paths, ...input.paths])] : [...new Set([...input.paths,...(!hasLiveInputs() ? automaticFieldScope.map(entry=>entry.path) : [])])];
  return { paths:scope, groups, input, key: JSON.stringify([context, scope, groups, lockedFieldKeys(), modelRevision, liveInputRevision()]) };
}

function cancelAutomaticRequest() {
  automaticVersion++;
  clearTimeout(automaticTimer);
  automaticTimer = null;
  automaticQueuedRun = null;
  automaticBusy = false;
}

function clearAutomaticPlan(paths = []) {
  if (!isAutomaticTransformPreview()) {
    automaticPlan = null;
    return;
  }
  automaticPlan = null;
  const scope = sharedStagingEnabled ? automaticStageScope(automaticFieldScope, null, paths) : { touched: [], fields: [] };
  automaticFieldScope = scope.fields;
  // Selection alone cannot withdraw shared work. With no automatic fields to
  // remove there is no preview change, publication or table paint to perform.
  if (sharedStagingEnabled && !scope.touched.length) return;
  setPreviewPlan(null, { touched: scope.touched });
  setPreviewSource(null);
  paintAutomaticPlan(null);
}

function scheduleAutomaticTransformPreview({ modelChanged = false, nativeStructural = false } = {}) {
  if (nativeRecompute && !nativeStructural && scheduleNativeRecompute()) {
    // Native publication owns the pending/validation gate. A selection change
    // must not leave the retired JS preview's busy flag latched after its ack.
    const gateChanged = automaticBusy || automaticBlocked || automaticFailed;
    cancelAutomaticRequest();
    automaticBlocked = automaticFailed = false;
    if (gateChanged) announceAutomaticScope();
    return;
  }
  if (nativeLiveFields && !hasStructuralLiveInputs() && !automaticPlan && !automaticFieldScope.length && !presetsFor(chainContext(), {allScopes:true}).length) {
    const gateChanged = automaticBusy || automaticBlocked || automaticFailed;
    cancelAutomaticRequest();
    automaticBlocked = automaticFailed = false;
    if (gateChanged) announceAutomaticScope();
    return;
  }
  if (modelChanged) modelRevision++;
  const snapshot = automaticSnapshot();
  if (isLiveImportBusy()) { cancelAutomaticRequest(); automaticBusy = true; announceAutomaticScope(); return; }
  if (automaticPaused || (previewPlan && !isAutomaticTransformPreview())) {
    cancelAutomaticRequest();
    automaticBlocked = true;
    if (previewPlan && !isAutomaticTransformPreview()) automaticPlan = null;
    announceAutomaticScope();
    return;
  }
  if (snapshot.key === automaticKey && !automaticBlocked) return;
  automaticBlocked = false;
  if (snapshot.key !== automaticKey && automaticKey === dismissedKey) dismissedKey = null;
  automaticKey = snapshot.key;
  cancelAutomaticRequest();
  automaticFailed = false;
  if ((!snapshot.groups.length && !hasLiveInputs()) || !snapshot.paths.length) {
    clearAutomaticPlan(snapshot.paths); announceAutomaticScope(); return;
  }
  if (snapshot.key === dismissedKey) { announceAutomaticScope(); return; }
  const version = automaticVersion;
  automaticBusy = true;
  // Raw typed values appear immediately. Apply remains disabled until the
  // current native result validates and transforms this exact revision.
  if (hasLiveInputs()) {
    automaticPlan = optimisticLivePlan();
    setPreviewPlan(automaticPlan); setPreviewSource('edits');
    paintAutomaticPlan(automaticPlan);
  }
  announceAutomaticScope();
  const run = async () => {
    automaticTimer = null;
    if (version !== automaticVersion) return;
    if (automaticInFlight) { automaticQueuedRun = run; return; }
    automaticInFlight = true;
    try {
      const plan = await invoke('preview_live_edits', { ...snapshot.input, paths:snapshot.paths, groups:nativeRecompute && !fullPlanContexts.has(chainContext()) && tagOnlyGroups(snapshot.groups) ? [] : snapshot.groups });
      if (version !== automaticVersion || automaticPaused || automaticSnapshot().key !== snapshot.key || (previewPlan && !isAutomaticTransformPreview())) return;
      automaticPlan = plan;
      const scope = sharedStagingEnabled ? automaticStageScope(automaticFieldScope, plan, snapshot.paths) : { touched: [], fields: [] };
      automaticFieldScope = scope.fields;
      setPreviewPlan(plan, { touched: scope.touched }); setPreviewSource(hasLiveInputs() ? 'edits' : 'transform');
      automaticBusy = false;
      paintAutomaticPlan(plan);
      if (!isAutomaticTransformPreview()) automaticPlan = null;
    } catch (error) {
      if (version !== automaticVersion) return;
      automaticBusy = false;
      automaticFailed = true;
      toast(String(error), true);
    } finally {
      automaticInFlight = false;
      const queued = automaticQueuedRun; automaticQueuedRun = null;
      if (queued) void queued();
      if (version === automaticVersion) { automaticBusy = false; announceAutomaticScope(); }
    }
  };
  automaticTimer = setTimeout(run, hasLiveInputs() ? 35 : 60);
}

function dismissAutomaticTransformPreview() {
  dismissedKey = automaticSnapshot().key;
  cancelAutomaticRequest();
  automaticPlan = null;
  nativeTransformPaths.clear(); nativeScopeKey=null;
  nativeDerivedFields.clear();
  nativeDismissed={revision:liveInputRevision(),groups:JSON.stringify([chainContext(),presetsFor(chainContext(),{allScopes:true}),lockedFieldKeys()])};
}

function pauseAutomaticTransformPreview() {
  automaticPaused = true;
  cancelAutomaticRequest();
}

// Marquee movement invalidates an in-flight result cheaply; its commit takes
// the full selection snapshot once, rather than serializing it every frame.
function invalidateAutomaticTransformPreview({ selectionOnly = false } = {}) {
  if (selectionOnly && !presetsFor(chainContext(), { allScopes: true }).length) return;
  cancelAutomaticRequest();
  automaticBlocked = true;
  automaticBusy = isAutomaticTransformPreview();
  announceAutomaticScope();
}

function resumeAutomaticTransformPreview({ dismiss = false } = {}) {
  automaticPaused = false;
  automaticBlocked = true;
  if (dismiss) dismissedKey = automaticSnapshot().key;
  if (!isAutomaticTransformPreview()) automaticPlan = null;
  scheduleAutomaticTransformPreview();
}

// Whether the chain is about to act on a staged plan rather than on the files
// (#142). One question, asked everywhere, so the block's wording and what the
// run actually does can never disagree.
function overStagedPlan() {
  return !!previewPlan && !isAutomaticTransformPreview() && previewPlan.changes.length > 0;
}

// Refresh the GENERATOR panel for the current selection (called on entering the
// mode). The rule chain persists across mode switches within a session.
function refreshGenerator() {
  const count = selectedPaths().length;
  const staged = overStagedPlan();
  // In the dialog the chain has no button, so the note about acting on a staged
  // plan would be describing a press that cannot happen there (#237).
  const inDialog = !el("transform-modal").hidden;
  el("transform-count").textContent = staged
    ? `· ${tn("count.stagedFiles", previewPlan.changes.length)}`
    : count
      ? `· ${tn("count.selected", count)}`
      : "";
  el("transform-over-plan").hidden = !staged || inDialog;
  el("transform-preview").textContent = t(
    staged ? "generator.cleanUpStaged" : "generator.previewChanges"
  );
  el("autonum-count").textContent = count ? `· ${tn("count.selected", count)}` : "";
  el("vinyl-count").textContent = count ? `· ${tn("count.selected", count)}` : "";
  presetChecklist.render();
}

// Stage the plan a run produced and report it. Shared by the single-chain and
// the checklist paths, and by both the on-disk and the over-a-plan cases (#142).
//
// `scopes` are the scopes that ran: a file name or extension makes this a
// rename, which has to apply through the rename path. Over a staged plan the
// source is the one already there — the plan is still the import / FROM NAME /
// rename it started as, and apply() branches on that to decide what to do with
// the pending-edits buffer — unless a file scope has now put a rename in it.
function stageRun(plan, scopes, wasStaged) {
  const renames = scopes.some((scope) => ["filename", "fileext"].includes(scope));
  setPreviewPlan(plan);
  if (!wasStaged) {
    setPreviewSource(renames ? "rename" : "transform");
  } else if (renames) {
    setPreviewSource("rename");
  }
  // Nothing to dismiss any more: the chain is pinned beside the table rather
  // than floating over it (#233), so the result lands in full view with the
  // rules that produced it still on screen to adjust.
  hooks.renderPreview(plan);
}

// What a run reports when it changed nothing — the staged case has its own
// wording, since "the selection" is not what it looked at.
function nothingChanged(wasStaged, subjectKey) {
  return t(wasStaged ? "toast.nothingChangedStaged" : "toast.nothingChangedSelection", {
    subject: t(subjectKey),
  });
}

// ---- auto-number selected tracks (#39) ----
// A "meaningful non-numeric position" — a vinyl side like "A1"/"B2" or a bare
// side letter — that we preserve rather than flatten: non-empty and not a plain
// run of digits.
function isVinylSide(value) {
  const v = (value || "").trim();
  return v !== "" && !/^\d+$/.test(v);
}

// Fill TrackNumber across the selection (mapping order) into the pending-edits
// buffer, then preview — so it flows through the usual apply/undo path. Options:
// start value, optional TrackTotal + disc, per-group restart when a grouping is
// active, and preserving existing vinyl-side positions.
function numberingEdits({ includeDisc = true } = {}) {
  const paths = hooks.orderPathsForDisplay(selectedPaths()); // same order as the file table
  if (paths.length === 0) {
    throw new Error(t("generator.selectToNumber"));
  }
  const start = Math.max(0, Math.floor(Number(el("autonum-start").value) || 1));
  const writeTotal = el("autonum-total").checked;
  const perGroup = el("autonum-per-group").checked && !!groupBy;
  const keepSides = el("autonum-keep-sides")?.checked ?? false;
  const discRaw = includeDisc ? el("autonum-disc").value.trim() : "";
  if (discRaw && !/^\d+$/.test(discRaw)) {
    throw new Error(t("generator.discWhole"));
  }
  const disc = discRaw ? String(Number(discRaw)) : "";

  // Assign a number to each writable file. A preserved vinyl side neither gets a
  // number nor consumes one, so the rest stay contiguous.
  const assigned = []; // { path, number, gkey }
  const groupNext = new Map(); // groupKey -> next number
  let flat = start;
  for (const path of paths) {
    const track = trackAt(path);
    if (!track) continue;
    if (keepSides && isVinylSide(track.tags.track)) continue;
    const gkey = perGroup ? groupKeyOf(track) : "";
    let n;
    if (perGroup) {
      n = groupNext.has(gkey) ? groupNext.get(gkey) : start;
      groupNext.set(gkey, n + 1);
    } else {
      n = flat++;
    }
    assigned.push({ path, number: n, gkey });
  }
  if (assigned.length === 0) {
    return [];
  }

  // TrackTotal (unpadded): per group when restarting, else the whole run.
  const groupTotals = new Map();
  if (writeTotal && perGroup) {
    for (const a of assigned) groupTotals.set(a.gkey, (groupTotals.get(a.gkey) || 0) + 1);
  }

  // The track-number tag is stored as a plain integer on every format (lofty
  // normalizes it), so zero-padding can't persist here — pad file names instead
  // via the RENAMER (%track:2%). We write the plain number.
  return assigned.flatMap(a => [
    {path:a.path, field:'track', value:String(a.number)},
    ...(writeTotal ? [{path:a.path, field:'tracktotal', value:String(perGroup ? groupTotals.get(a.gkey) : assigned.length)}] : []),
    ...(disc ? [{path:a.path, field:'disc', value:disc}] : []),
  ]);
}

async function numberTracks(options = {}) {
  let values;
  try { values = numberingEdits(options); } catch (error) { toast(error.message, true); return false; }
  if (!values.length) { toast(t("generator.nothingToNumber")); return false; }
  for (const {path, field, value} of values) {
    if (!edits.has(path)) edits.set(path, new Map());
    edits.get(path).set(field, value);
  }
  hooks.renderTracks();
  await hooks.previewEdits();
  return true;
}

// Decompose vinyl-side track values in the selection into a plain track number
// plus a disc number, staged into the pending-edits buffer. For files already
// tagged "A1"/"B2" (e.g. by another tool) — the side can't live in the integer
// track tag, so it moves to the disc field. A bare side ("B", the whole side is
// one track) has no digit, so its track becomes 1.
async function splitVinylSides() {
  const paths = selectedPaths();
  if (paths.length === 0) {
    toast(t("generator.selectToSplit"), true);
    return;
  }
  let changed = 0;
  const entries = [];
  const locked = new Set(lockedFieldKeys());
  for (const path of paths) {
    const raw = currentFieldValue(path, "track");
    const parsed = parseVinylPosition(raw);
    if (!parsed) continue;
    // Keep the original vinyl position available to renaming masks.
    const parts = [["track", parsed.track ?? "1"], ["disc", parsed.disc], ["custom:POSITION", raw.trim()]];
    const allowed = parts.filter(([field]) => !locked.has(field));
    if (allowed.length) changed += 1;
    entries.push(...allowed.map(([field, value]) => ({path, field, value})));
  }
  if (changed === 0) {
    toast(t("generator.noSides"));
    return;
  }
  if (isRemoteWorkspaceActive()) {
    try {
      await prepareRemoteDraft('draft.create', {
        paths:[...new Set(entries.map(entry => entry.path))], edits:entries,
      });
    } catch (error) {
      toast(error?.message ?? String(error), true);
      return;
    }
  } else {
    for (const {path, field, value} of entries) {
      if (!edits.has(path)) edits.set(path, new Map());
      edits.get(path).set(field, value);
    }
    hooks.renderTracks();
    await hooks.previewEdits();
  }
  toast(t("toast.splitSides", { positions: tn("unit.vinylPosition", changed) }));
}

// Run the ticked presets over the selection, or over the staged plan when there
// is one (#142). Order is the preset list's, so a preset that rewrites the file
// name and one that rewrites its extension compose into a single rename instead
// of the second undoing the first.
async function previewTransform() {
  const groups = presetsFor("generator");
  if (!groups.length) {
    toast(t("presets.noneTicked"), true);
    return;
  }
  const wasStaged = overStagedPlan();
  const paths = selectedPaths();
  if (!wasStaged && !paths.length) {
    toast(t("toast.selectOneFile"), true);
    return;
  }
  try {
    // Reported from the plan just built, not from the staged one (#145): an
    // empty plan makes renderPreview leave the diff state, which clears the
    // staged plan out from under the message below.
    if (isRemoteWorkspaceActive()) {
      const scope = wasStaged ? previewPlan.changes.map(change => change.path) : paths;
      const plan = await prepareRemoteDraft('draft.transform', {paths:scope, groups});
      toast(plan?.changes.length
        ? t('toast.previewing', {files:tn('unit.file', plan.changes.length)})
        : nothingChanged(wasStaged, 'subject.theseGroups'), !plan?.changes.length);
      return;
    }
    const plan = wasStaged
      ? await invoke("preview_transform_over_plan", { plan: previewPlan, groups })
      : await invoke("preview_transform_groups", { paths, groups });
    stageRun(
      plan,
      groups.flatMap((g) => g.rules.map((r) => r.scope)),
      wasStaged,
    );
    toast(
      plan.changes.length
        ? t("toast.previewing", { files: tn("unit.file", plan.changes.length) })
        : nothingChanged(wasStaged, "subject.theseGroups"),
      plan.changes.length === 0
    );
  } catch (e) {
    toast(String(e), true);
  }
}

// ---- the chain, reachable from any mode (#149, #239) ----
//
// The cleanup a chain does is almost always cleanup after something done in
// another mode — tags just read out of file names, a just-finished import — so
// requiring a trip into GENERATOR to set one up is backwards.
//
// It has been three things: a popover over the table, which covered the rows it
// was about to change; then a panel pinned to the side column, which took a
// third of the room the mode's own panel needed. The same mistake in two sizes
// — permanent space beside the work for something you configure once and then
// never touch. It is a dialog now: the chain runs by itself as part of each
// action (#237), so this is only where it is set up.
//
// The mechanism has not changed and is the whole trick: `#transform-block` is
// MOVED, not copied, so there is one chain, one set of elements and one set of
// listeners, and no two entry points can drift. In GENERATOR it stays in the
// panel that owns it — that mode IS the transform panel and has the room.
// (FROM NAME's chain is a different chain over different values — #144 — not a
// third entry point to this one.)

// Keep each producing job's checked set. Editor and read-only modes use the
// independent selection set; typed values still require their own Stage and
// are never consumed by an automatic transform preview.
function chainContext() {
  if (currentMode === "generator") return "generator";
  if (currentMode === "renamer") return "renamer";
  if (currentMode !== "tagger") return "generator";

  return "generator";
}

// The job the block is showing the checklist for, so each row can say whether
// its preset has anything for that job.
let shownContext = null;

function swapChainTo(context) {
  if (context === shownContext) return;
  shownContext = context;
  presetChecklist.render();
}

// What each job's chain says about itself in the dialog, since it has no button
// of its own to say it.
const CONTEXT_NOTES = {
  online: "generator.note.online",
  fromname: "generator.note.fromname",
  renamer: "generator.note.renamer",
};
const CONTEXT_TITLES = {
  online: "generator.title.online",
  fromname: "generator.title.fromname",
  renamer: "generator.title.renamer",
};

function transformModalOpen() {
  return !el("transform-modal").hidden;
}

function openTransformModal() {
  if (el("transform-home").closest('.docked-transformations')) {
    document.dispatchEvent(new CustomEvent('tagrex:reveal-module', { detail: 'transformations' }));
    return;
  }
  const context = chainContext();
  if (!context || context === "generator") return;
  el("transform-modal-title").textContent = t(CONTEXT_TITLES[context]);
  paintContextNote(context);
  el("transform-context-note").hidden = false;
  // No run button here: the context's own action runs the chain (#237).
  el("transform-preview").hidden = true;
  el("transform-block").classList.add("in-dialog");
  el("transform-modal-body").append(el("transform-block"));
  el("transform-modal").hidden = false;
  refreshGenerator();
}

// The job's note, then what runs for it (#556): how many ticked presets and
// rules, the same count the wand shows.
function paintContextNote(context) {
  const presets = presetsFor(context).length;
  const rules = activeRuleCount(context);
  const runs = escapeHtml(t("generator.note.runs", { presets: "\u0001", rules: "\u0002" }))
    .replace("\u0001", `<b>${escapeHtml(tn("unit.preset", presets))}</b>`)
    .replace("\u0002", `<b>${escapeHtml(tn("unit.rule", rules))}</b>`);
  el("transform-context-note").innerHTML = `${escapeHtml(t(CONTEXT_NOTES[context]))} ${runs}`;
}

function closeTransformModal() {
  if (!transformModalOpen()) return;
  el("transform-modal").hidden = true;
  el("transform-context-note").hidden = true;
  el("transform-preview").hidden = chainContext() !== "generator";
  el("transform-block").classList.remove("in-dialog");
  el("transform-home").after(el("transform-block"));
  refreshTransformButton();
}

// Where the block belongs when no dialog holds it, and whether the button that
// opens the dialog is offered at all.
function syncTransformPlacement() {
  const context = chainContext();
  if (!transformModalOpen()) {
    el("transform-preview").hidden = context !== "generator";
    el("transform-over-plan").hidden = context !== "generator" || !overStagedPlan();
    el("groups-menu").inert = !context;
    el("groups-menu").setAttribute('aria-disabled', String(!context));
  }
  // The dialog edits the context it was opened for; leaving that context closes
  // it rather than quietly retargeting what is being typed into it.
  if (transformModalOpen() && context !== shownContext) {
    closeTransformModal();
  } else if (!transformModalOpen()) {
    swapChainTo(context);
    el("transform-home").after(el("transform-block"));
  }
  // Offered only where a chain applies (#236): not in EDITOR, not in the modes
  // that produce no values, and not in GENERATOR, where the block is already on
  // screen and the button would pull it out of the panel it sits in.
  el("transform-btn").hidden = !context || context === "generator";
  refreshTransformButton();
  scheduleAutomaticTransformPreview();
}

// The button carries what the dialog would otherwise have to be opened to learn
// (#239): a dot while this job has rules, and how many in the tooltip. The
// chain runs on its own now, so "is anything going to happen to my values?"
// has to be answerable without opening anything.
function refreshTransformButton() {
  const btn = el("transform-btn");
  const context = chainContext();
  const count = context ? activeRuleCount(context) : 0;
  btn.classList.toggle("has-rules", count > 0);
  btn.title = count
    ? t("generator.chainBtn.some", { rules: tn("unit.rule", count) })
    : t("generator.chainBtn.none");
  btn.setAttribute("aria-label", btn.title);
  // The title is off the element while the pointer is on it (#230).
  if (btn.dataset.tipText) btn.dataset.tipText = btn.title;
}

// ---- wire up ----
// The checklist inside the block (#392): which presets run. A tick takes effect
// at once — the job's own read-out and any plan staged from it redo themselves
// (#248), and the wand button's dot follows.
const workbench = createTransformationWorkbench({
  rerender: () => presetChecklist.render(),
  enable: group => { setPresetActive(group, true, shownContext || 'generator'); refreshTransformButton(); presetChecklist.render(); },
});
const presetChecklist = createPresetChecklist({
  onInspect: workbench.inspect,
  isInspected: workbench.isInspected,
  onRender: workbench.refresh,
  renderDetails: workbench.renderDetails,
  menu: "groups-menu",
  context: () => shownContext || "generator",
  // The set of the job the checklist is showing (#555).
  isActive: (group) => isPresetActive(group, shownContext || "generator"),
  setActive: (group, on) => {
    setPresetActive(group, on, shownContext || "generator");
    refreshTransformButton();
    if (transformModalOpen()) paintContextNote(shownContext);
    presetChecklist.render();
  },
  // Standalone preview can target tags and names in every mode. The current
  // job's normal import/rename chain still filters its own applicable scopes.
  appliesTo: group => presetAppliesTo(group, 'generator'),
  ruleCount: group => presetRuleCount(group, 'generator'),
});
for (const context of ['generator', 'online', 'fromname', 'renamer']) {
  onChainChanged(context, scheduleAutomaticTransformPreview);
}
// Saved/built-in preset shelves arrive asynchronously on startup.
new MutationObserver(() => scheduleAutomaticTransformPreview()).observe(el('groups-menu'), { childList: true });
// Transfer a tag-only staged plan before recording its next edit, so reverting
// a cell to the disk value cannot resurrect the previous proposal.
function adoptTagOnlyPreview() {
  if (sharedStagingEnabled) return;
  if (!previewPlan || isAutomaticTransformPreview() || !previewPlan.changes.every(change => !change.rename_to && !change.cover_change && !change.block_changes?.length)) return;
  for (const change of previewPlan.changes) {
    if (!edits.has(change.path)) edits.set(change.path, new Map());
    for (const field of change.tag_changes || []) if (!edits.get(change.path).has(field.field)) edits.get(change.path).set(field.field, field.new ?? '');
  }
  setPreviewPlan(null); setPreviewSource(null);
}
document.addEventListener('tagrex:live-input', event => {
  if (nativeLiveFields && event.detail?.nativeScalar && !fullPlanContexts.has(chainContext()) && tagOnlyGroups(presetsFor(chainContext(),{allScopes:true}))) return;
  adoptTagOnlyPreview();
  scheduleAutomaticTransformPreview({nativeStructural:!event.detail?.nativeScalar});
});
window.addEventListener('pagehide', pauseAutomaticTransformPreview, { once: true });
// A preset changed in the editor: keep a renamed one ticked, then let every job
// see the new rules.
onPresetsChanged((renamed) => {
  if (renamed) {
    if (Array.isArray(renamed)) renameActivePreset(renamed);
    else renameActivePreset(renamed.from, renamed.to);
  }
  renderAllGroupsMenus();
  refreshTransformButton();
  notifyChainChanged();
});
el("transform-preview").addEventListener("click", previewTransform);
el("transform-btn").addEventListener("click", () =>
  transformModalOpen() ? closeTransformModal() : openTransformModal()
);
el("transform-modal-close").addEventListener("click", closeTransformModal);
// Backdrop click and Escape, the way every other dialog here closes.
el("transform-modal").addEventListener("click", (e) => {
  if (e.target === el("transform-modal")) closeTransformModal();
});
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && transformModalOpen()) closeTransformModal();
});
el("vinyl-split").addEventListener("click", splitVinylSides);
// Rule reorder is wired per-card by the chain component via enablePointerReorder
// (grip drag), with ↑/↓ as the fallback — no container-level HTML5 DnD (#88).

export {
  adoptSharedPreview,
  adoptTagOnlyPreview,
  isAutomaticTransformPreview,
  isAutomaticTransformRefresh,
  automaticTransformScope,
  scheduleAutomaticTransformPreview,
  dismissAutomaticTransformPreview,
  pauseAutomaticTransformPreview,
  invalidateAutomaticTransformPreview,
  resumeAutomaticTransformPreview,
  openTransformModal,
  syncTransformPlacement,
  refreshTransformButton,
  numberTracks,
  numberingEdits,
  previewTransform,
  refreshGenerator,
  splitVinylSides,
};

export function liveIntentOptions() {
  const groups=presetsFor(chainContext(),{allScopes:true});
  if(!tagOnlyGroups(groups) || fullPlanContexts.has(chainContext()))return {};
  const paths=[...new Set([...selectedPaths(),...liveInputs().paths])];
  if(nativeRecompute && groups.length)for(const path of paths)nativeTransformPaths.add(path);
  return groups.length || nativeRecompute ? {groups,paths} : {};
}
