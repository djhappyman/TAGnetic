import {
  callRemoteTool, captureRemoteTools, currentRemoteSource, isRemoteWorkspaceActive, isWorkspaceSourceSwitching,
  markWorkspaceDisconnected, prepareRemoteDraft, remoteTaggingAvailable,
} from './workspace-source.js';
import { readRemoteArtworkSelection, sshDisconnected } from '../lib/ssh-workbench';
import { adoptLiveCoverPlan } from "./live-preview.js";
import { mount } from "svelte";
import CoverArtWell from "../components/CoverArtWell.svelte";
import "../cover-art.css";
// Cover art (#41, #102, #133, #143 split it out of app.js).
//
// The cover well in EDITOR — what the selection currently carries, embedding a
// picked or dropped image, exporting one next to the files, and removing it.
// Every change goes through the ordinary preview/apply/undo path; only the
// export bypasses it, because it writes a new file and touches no track.
//
// This surface edits the main cover. Replacement uses the existing native
// front-cover operation, which preserves other embedded images.
import { el, toast } from "./dom.js";
import { t, tn } from "./i18n.js";
import { invoke, TAURI } from "./invoke.js";
import { hooks } from "./hooks.js";
import { previewPlan, diffByPath, selectedPaths, captureSelection, isSelectionCurrent, setPreviewPlan, setPreviewSource, trackAt, tracks } from "./state.js";

const coverWell = el("cover-well");
const coverFileInput = el("cover-file");

let coverSubject = null;
let diskCoverSummary = null;
let lastRenderedCoverSummary = null;
let renderedCoverSubject = null;
let pickSubject = null;
let coverRequest = 0;
let coverReadsActive = 0;
let queuedCoverRead = null;
const remoteCoverCache = new Map();
let coverViewModel = { selected: 0, loading: false, images: [], mixed: false, withCover: 0, external: false, action: () => {} };
const coverView = mount(CoverArtWell, { target: coverWell, props: { initial: coverViewModel } });
let nativePickActive = false;

// Artwork follows the selected files and saved library, not text-field
// revisions. A tag edit must not invalidate an otherwise valid image read.
function isCoverSubjectCurrent(subject) {
  if (subject?.remote) {
    const paths = selectedPaths();
    const id = currentRemoteSource()?.connectionId;
    return isRemoteWorkspaceActive() && subject.connectionId === id &&
      paths.length === subject.paths.length && paths.every((path, index) => path === subject.paths[index]);
  }
  return !!subject && subject.library === tracks && subject.paths === selectedPaths();
}

// Keep at most two native reads outstanding; replace any waiting job with the
// newest subject. Freshness checks still protect reverse completion order.
async function readCurrentCoverSummary(subject) {
  if (coverReadsActive >= 2) {
    const proceed = await new Promise(resolve => {
      queuedCoverRead?.(false);
      queuedCoverRead = resolve;
    });
    if (!proceed || !isCoverSubjectCurrent(subject)) return null;
  }
  if (!isCoverSubjectCurrent(subject)) return null;
  coverReadsActive++;
  try { return await invoke("read_cover_summary", { paths: subject.paths }); }
  finally {
    coverReadsActive--;
    const next = queuedCoverRead;
    queuedCoverRead = null;
    next?.(true);
  }
}
// ---- cover art ----
async function chooseCover() {
  if (selectedPaths().length === 0) {
    toast(t("toast.cover.selectEmbed"), true);
    return;
  }
  if (nativePickActive) return;
  const subject = captureSelection();
  if (!isSelectionCurrent(subject)) return;
  pickSubject = subject;
  const dialog = window.__TAURI__?.dialog;
  if (!dialog?.open) {
    coverFileInput.value = "";
    coverFileInput.click();
    return;
  }
  // Native dialogs can start beside the selected audio files; browser file
  // inputs intentionally cannot choose a directory on the user's behalf.
  const first = subject.paths[0];
  const separator = Math.max(first.lastIndexOf("/"), first.lastIndexOf("\\"));
  const defaultPath = !isRemoteWorkspaceActive() && separator >= 0 ? first.slice(0, separator + 1) : undefined;
  nativePickActive = true;
  try {
    const chosen = await dialog.open({
      multiple: false, directory: false, defaultPath,
      filters: [{ name: t("editor.coverArt"), extensions: ["jpg", "jpeg", "png", "webp", "gif", "bmp", "avif"] }],
    });
    if (typeof chosen !== "string" || !isSelectionCurrent(subject)) return;
    await previewCoverPath(chosen, subject);
  } catch (error) {
    if (isSelectionCurrent(subject)) toast(String(error), true);
  } finally { nativePickActive = false; }
}

async function onCoverChosen() {
  const file = coverFileInput.files[0];
  if (!file || !isSelectionCurrent(pickSubject)) return;
  await embedCoverFile(file, pickSubject);
}

// Read an image File into a cover DTO ({ mime, data_base64 }).
async function readImageFile(file) {
  const dataUrl = await new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result);
    reader.onerror = reject;
    reader.readAsDataURL(file);
  });
  // dataUrl is "data:<mime>;base64,<data>"
  const comma = dataUrl.indexOf(",");
  return {
    mime: dataUrl.slice(5, dataUrl.indexOf(";")),
    data_base64: dataUrl.slice(comma + 1),
  };
}

// Read an image File, base64-encode it, and preview embedding it as the front
// cover of the selection. Used by the file picker and the well's HTML5 drop
// (browser-dev). In the packaged app a dropped cover arrives as a path instead
// — see embedCoverFromPath (#133).
async function embedCoverFile(file, subject = captureSelection()) {
  if (!file.type.startsWith("image/")) {
    toast(t("toast.cover.dropImage"), true);
    return;
  }
  if (selectedPaths().length === 0) {
    toast(t("toast.cover.selectEmbed"), true);
    return;
  }
  await embedCoverDto(await readImageFile(file), subject);
}

// Native picks and drops stay in Rust from source read through plan creation.
// Older running native builds retain their existing DTO command pair.
function isMissingCoverPathCommand(error) {
  const failure = error?.failure ?? error;
  return typeof failure === "string" && failure === "Command preview_cover_embed_path not found";
}

async function previewCoverPath(imagePath, subject) {
  if (!isSelectionCurrent(subject)) return;
  if (TAURI && isRemoteWorkspaceActive()) {
    const cover = await TAURI.invoke("read_cover_image", {path:imagePath});
    if (isSelectionCurrent(subject)) await embedCoverDto(cover, subject);
    return;
  }
  if (TAURI) {
    try {
      const plan = await invoke("preview_cover_embed_path", { paths: subject.paths, imagePath });
      if (isSelectionCurrent(subject)) adoptCoverEmbedPlan(plan, subject.paths);
      return;
    } catch (error) {
      // Only Tauri's missing-command response permits the compatibility path.
      // Invalid sources, I/O failures and validation errors must stay visible.
      if (!isMissingCoverPathCommand(error)) throw error;
    }
  }
  if (!isSelectionCurrent(subject)) return;
  const cover = await invoke("read_cover_image", { path: imagePath });
  // Older readers omitted the kind, which their decoder treated as Other.
  // A picked or dropped source always represents the front cover.
  if (!cover.kind) cover.kind = "front";
  if (isSelectionCurrent(subject)) await embedCoverDto(cover, subject);
}

// A packaged-app drag-drop event supplies a path instead of a browser File.
async function embedCoverFromPath(path) {
  const subject = captureSelection();
  if (subject.paths.length === 0) {
    toast(t("toast.cover.selectEmbed"), true);
    return;
  }
  try {
    await previewCoverPath(path, subject);
  } catch (e) {
    if (isSelectionCurrent(subject)) toast(String(e), true);
  }
}

function adoptCoverEmbedPlan(plan, paths) {
  adoptLiveCoverPlan(plan, paths);
  toast(
    plan.changes.length
      ? t("toast.cover.preview", { files: tn("unit.file", plan.changes.length) })
      : t("toast.cover.sameCover")
  );
}

// Preview embedding a cover DTO ({ mime, data_base64 }) as the front cover of
// the current selection — shared by browser files, legacy native reads and
// the release card. Native path previews adopt the same ordinary cover plan.
async function embedCoverDto(cover, subject = captureSelection()) {
  if (!isSelectionCurrent(subject)) return;
  const paths = subject.paths;
  if (paths.length === 0) {
    toast(t("toast.cover.selectEmbed"), true);
    return;
  }
  try {
    if (isRemoteWorkspaceActive()) {
      const plan = await prepareRemoteDraft('draft.artwork', {
        paths, coverUpload:{data_base64:cover.data_base64, kind:cover.kind || 'front'},
      }, () => isSelectionCurrent(subject));
      if (!isSelectionCurrent(subject)) return;
      const selected = new Set(paths);
      const count = plan?.changes.filter(change => selected.has(change.path) && change.cover_change).length || 0;
      toast(count ? t('toast.cover.preview', {files:tn('unit.file', count)}) : t('toast.cover.sameCover'));
      return;
    }
    const plan = await invoke("preview_cover_embed", { paths, cover });
    if (!isSelectionCurrent(subject)) return;
    adoptCoverEmbedPlan(plan, paths);
  } catch (e) {
    toast(String(e), true);
  }
}

// Preview removing the embedded cover from the selection, through the normal
// preview/apply/undo path.
async function previewCoverRemove() {
  const subject = captureSelection();
  const paths = subject.paths;
  if (paths.length === 0) {
    toast(t("toast.cover.selectRemove"), true);
    return;
  }
  try {
    if (isRemoteWorkspaceActive()) {
      const plan = await prepareRemoteDraft('draft.artwork', {paths, remove:true});
      const selected = new Set(paths);
      const count = plan?.changes.filter(change => selected.has(change.path) && change.cover_change).length || 0;
      toast(count ? t('toast.cover.previewRemoval', {files:tn('unit.file', count)}) : t('toast.cover.noneHaveCover'));
      return;
    }
    const pending = previewPlan;
    const plan = await invoke("preview_cover_remove", { paths });
    // Keep the first pending entry, matching find() even for duplicate paths.
    // These indexes belong only to this response; no plan cache can go stale.
    const changed = new Set(plan.changes.map(change => change.path));
    let pendingByPath;
    for (const path of paths) {
      if (changed.has(path)) continue;
      // Small selections keep the cheap early-exit search. Build the bulk
      // index only if a missing native change actually needs pending artwork.
      let incoming;
      if (paths.length <= 4) {
        incoming = pending?.changes?.find(change => change.path === path)?.cover_change;
      } else {
        if (!pendingByPath) {
          pendingByPath = new Map();
          for (const change of pending?.changes || []) if (!pendingByPath.has(change.path)) pendingByPath.set(change.path, change);
        }
        incoming = pendingByPath.get(path)?.cover_change;
      }
      if (incoming?.new?.length) {
        plan.changes.push({path,rename_to:null,tag_changes:[],cover_change:{old:incoming.old || [],new:[]},sidecar_renames:[],block_changes:[],copy:false,rename_root:null,creates_folder:false,folder_extras:[]});
        changed.add(path);
      }
    }
    if (!isSelectionCurrent(subject)) return;
    adoptLiveCoverPlan(plan, paths);
    toast(
      plan.changes.length
        ? t("toast.cover.previewRemoval", { files: tn("unit.file", plan.changes.length) })
        : t("toast.cover.noneHaveCover")
    );
  } catch (e) {
    toast(String(e), true);
  }
}

// Preview wiping every text tag from the selection for a fresh start (#94),
// through the normal preview/apply/undo path. The cover and DJ cue points are
// kept; the diff is the review, and undo reverses it.
async function previewClearTags() {
  if (isWorkspaceSourceSwitching()) return;
  const subject = captureSelection();
  const paths = subject.paths;
  if (paths.length === 0) {
    toast(t("toast.cover.selectClear"), true);
    return;
  }
  const remote = isRemoteWorkspaceActive();
  const source = currentRemoteSource();
  const current = () => !isWorkspaceSourceSwitching() && isRemoteWorkspaceActive() === remote &&
    currentRemoteSource() === source && isSelectionCurrent(subject);
  try {
    if (remote) {
      const groups = captureRemoteTools(paths);
      const plans = await Promise.allSettled(groups.map(({scope, paths}) => scope.prepare('draft.clear_tags', {paths})));
      if (!current()) return;
      const failure = plans.find(plan => plan.status === 'rejected');
      if (failure) throw failure.reason;
      const selected = new Set(paths);
      const count = plans.reduce((total, plan) => total + (plan.value?.changes.filter(change =>
        selected.has(change.path) && change.tag_changes.some(field => field.new == null || field.new === '')).length ?? 0), 0);
      toast(count ? t("toast.cover.previewClear", {files:tn("unit.file", count)}) : t("toast.cover.nothingToClear"));
      return;
    }
    const plan = await invoke("preview_clear_tags", { paths });
    if (!current()) return;
    setPreviewPlan(plan);
    setPreviewSource("clear");
    hooks.renderPreview(previewPlan);
    toast(
      previewPlan.changes.length
        ? t("toast.cover.previewClear", { files: tn("unit.file", previewPlan.changes.length) })
        : t("toast.cover.nothingToClear")
    );
  } catch (e) {
    if (current()) toast(String(e), true);
  }
}

// ---- cover well (#editor design pass) ----
// A thumbnail + state + actions that replaces the two bare Embed/Export buttons.
async function renderRemoteCover(subject, request) {
  const selected = subject.paths.length;
  const source = currentRemoteSource();
  const current = () => request === coverRequest && coverSubject === subject && isCoverSubjectCurrent(subject);
  const model = { selected, loading:false, images:[], mixed:false, withCover:0,
    external:false, readOnly:true, action:() => {} };
  lastRenderedCoverSummary = null;
  renderedCoverSubject = null;
  coverWell.className = 'cover-well empty';
  const paths = subject.paths.filter(path => trackAt(path)?.has_cover !== false);
  const supported = source?.hello.capabilities.includes('track.artwork');
  const key = subject.coverKey;
  const cached = remoteCoverCache.get(subject.connectionId);
  try {
    if (!source || (paths.length && !supported)) {
      coverViewModel = {...model, emptyLabel:t(source ? 'cover.remoteUpdate' : 'cover.remoteOffline')};
      await coverView.update(coverViewModel);
      return;
    }
    let summary = cached?.key === key ? cached.summary : null;
    if (!summary && paths.length) {
      coverViewModel = {...model, loading:true};
      await coverView.update(coverViewModel);
      if (!current()) return;
      coverWell.inert = false;
      const read = readRemoteArtworkSelection(subject.connectionId, paths, selected);
      subject.cancelArtwork = read.cancel;
      try {
        summary = await read.result;
      } finally {
        subject.cancelArtwork = null;
      }
      if (!summary) return;
    }
    if (!current()) return;
    diskCoverSummary = summary ?? {total:selected, with_cover:0, distinct:false, samples:[]};
    remoteCoverCache.delete(subject.connectionId);
    remoteCoverCache.set(subject.connectionId, {key, paths:subject.paths, summary:diskCoverSummary});
    if (remoteCoverCache.size > 8) remoteCoverCache.delete(remoteCoverCache.keys().next().value);
    await renderPendingCoverSummary();
  } catch (error) {
    if (!current()) return;
    coverSubject = null; // A later refresh can retry a failed read.
    coverViewModel = { ...model, loading:false, emptyLabel:t('artwork.failed') };
    await coverView.update(coverViewModel);
    if (sshDisconnected(error)) markWorkspaceDisconnected(subject.connectionId);
  } finally {
    if (request === coverRequest) {
      coverWell.inert = false;
      coverWell.removeAttribute('aria-busy');
    }
  }
}

function remoteCoverKey(paths) {
  return JSON.stringify(paths.map(path => {
    const track = trackAt(path);
    return [path, track?.has_cover, track?.size_bytes, track?.modified];
  }));
}

function invalidateRemoteCover(connectionId, matches) {
  const affected = paths => !matches || paths.some(matches);
  const cached = remoteCoverCache.get(connectionId);
  if (cached && affected(cached.paths)) remoteCoverCache.delete(connectionId);
  if (coverSubject?.remote && coverSubject.connectionId === connectionId && affected(coverSubject.paths)) {
    coverSubject.cancelArtwork?.();
    coverSubject = null;
    diskCoverSummary = null;
  }
}

// Reflects the selection's cover state: none / one shared / mixed.
async function refreshCoverWell() {
  const coverKey = isRemoteWorkspaceActive() ? remoteCoverKey(selectedPaths()) : null;
  if (isCoverSubjectCurrent(coverSubject) && (!coverSubject?.remote || coverSubject.coverKey === coverKey)) {
    renderPendingCoverSummary();
    return;
  }
  coverSubject?.cancelArtwork?.();
  const subject = captureSelection();
  if (isRemoteWorkspaceActive()) {
    subject.remote = true;
    subject.connectionId = currentRemoteSource()?.connectionId;
    subject.coverKey = coverKey;
  }
  const request = ++coverRequest;
  coverView.invalidatePending();
  const paths = subject.paths;
  coverSubject = subject;
  diskCoverSummary = null;
  externalCover = null;
  // Keep the displayed image mounted while the next subject is read/decoded.
  // Stale controls cannot act on the previous subject during that interval.
  coverWell.inert = true;
  coverWell.setAttribute("aria-busy", "true");
  if (paths.length === 0) {
    lastRenderedCoverSummary = null;
    renderedCoverSubject = null;
    coverViewModel = { selected: 0, loading: false, images: [], mixed: false, withCover: 0, external: false, readOnly:subject.remote, action: () => {} };
    coverWell.className = "cover-well empty";
    await coverView.update(coverViewModel);
    if (request !== coverRequest) return;
    coverWell.inert = false;
    coverWell.removeAttribute("aria-busy");
    return;
  }
  if (subject.remote) {
    await renderRemoteCover(subject, request);
    if (diskCoverSummary && request === coverRequest && coverSubject === subject && isCoverSubjectCurrent(subject)) {
      await showExternalCoverAction(subject, request);
    }
    return;
  }
  try {
    const summary = await readCurrentCoverSummary(subject);
    if (!summary || request !== coverRequest || !isCoverSubjectCurrent(subject)) return;
    diskCoverSummary = summary;
    await renderPendingCoverSummary();
    if (request !== coverRequest || !isCoverSubjectCurrent(subject)) return;
    coverWell.inert = false;
    coverWell.removeAttribute("aria-busy");
    await showExternalCoverAction(subject, request);
  } catch (e) {
    if (request !== coverRequest || !isCoverSubjectCurrent(subject)) return;
    coverWell.removeAttribute("aria-busy");
    coverWell.inert = false;
    coverSubject = null; // A later refresh can retry a failed read.
    coverView.update({ ...coverViewModel, loading: false });
    toast(String(e), true);
  }
}

// The external cover (folder.jpg/cover.jpg next to the tracks), when present —
// offered as a one-click embed under the well (#41).
let externalCover = null;

async function showExternalCoverAction(subject, request) {
  const paths = subject.paths;
  externalCover = null;
  let found;
  try {
    if (subject.remote) {
      if (!currentRemoteSource()?.hello.capabilities.includes('workspace.folder_artwork')) return;
      found = await callRemoteTool('desktop.folder_artwork', { paths });
    } else {
      found = await invoke("read_external_cover", { paths });
    }
  } catch {
    return; // best-effort; the well already rendered
  }
  if (!found || request !== coverRequest || coverSubject !== subject || !isCoverSubjectCurrent(subject)) return;
  externalCover = { image: subject.remote ? null : found, subject };
  coverViewModel = { ...coverViewModel, external: true };
  coverView.update(coverViewModel, false);
}

// Embed the external cover file (folder.jpg/cover.jpg) into the selection (#41),
// through the same preview/apply/undo path as any other cover.
async function embedExternalCover() {
  const current = externalCover;
  if (!current || !isCoverSubjectCurrent(current.subject) || current.subject !== coverSubject) return;
  if (current.subject.remote) {
    if (!remoteTaggingAvailable()) return;
    try {
      const { paths } = current.subject;
      const plan = await prepareRemoteDraft('desktop.stage_folder_artwork', { paths },
        () => isCoverSubjectCurrent(current.subject));
      if (!isCoverSubjectCurrent(current.subject)) return;
      const selected = new Set(paths);
      const count = plan?.changes.filter(change => selected.has(change.path) && change.cover_change).length || 0;
      toast(count ? t('toast.cover.preview', { files: tn('unit.file', count) }) : t('toast.cover.sameCover'));
    } catch (error) {
      if (isCoverSubjectCurrent(current.subject)) toast(error?.message ?? String(error), true);
    }
    return;
  }
  await embedCoverDto(current.image, captureSelection());
}

// Project pending artwork over the cached disk summary. Typing tag values
// never causes another artwork read or resets an unchanged lightbox/image.
function renderPendingCoverSummary() {
  if (!diskCoverSummary || !isCoverSubjectCurrent(coverSubject)) return;
  let selected;
  const changes = [];
  // A single-file Inspector must not walk a library-sized stage on each
  // acknowledgement. Broad selections still use the smaller staged list.
  const staged = previewPlan?.changes || [];
  const candidates = diffByPath && coverSubject.paths.length < staged.length
    ? coverSubject.paths.map(path => diffByPath.get(path)) : staged;
  for (const change of candidates) {
    if (!change?.cover_change) continue;
    selected ??= new Set(coverSubject.paths);
    if (selected.has(change.path)) changes.push(change);
  }
  let summary = {...diskCoverSummary, pendingArtwork: changes.length > 0,
    readOnly: Boolean(coverSubject.remote && !remoteTaggingAvailable())};
  if (changes.length) {
    let count = summary.with_cover;
    for (const change of changes) count += Number(change.cover_change.new.length > 0) - Number(change.cover_change.old.length > 0);
    const sets = changes.map(change => change.cover_change.new);
    const images = sets.map(set => set.find(image => image.kind === 'front') || set[0]).filter(Boolean);
    const untouched = coverSubject.paths.length - changes.length;
    if (untouched && summary.with_cover) images.push(...summary.samples);
    const first = images[0];
    const distinct = images.some(image => image.data_base64 !== first?.data_base64 || image.mime !== first?.mime) || (count > 0 && count < summary.total);
    summary = {...summary, with_cover:Math.max(0,Math.min(summary.total,count)), distinct, samples:first ? [first] : []};
  }
  const previous = lastRenderedCoverSummary;
  const sameImages = previous && previous.samples.length === summary.samples.length && previous.samples.every((image,index) => {
    const next = summary.samples[index];
    return image.mime === next.mime && image.data_base64 === next.data_base64 && image.description === next.description;
  });
  if (renderedCoverSubject === coverSubject && previous && previous.total === summary.total && previous.with_cover === summary.with_cover && previous.distinct === summary.distinct && previous.pendingArtwork === summary.pendingArtwork && previous.readOnly === summary.readOnly && sameImages) return;
  lastRenderedCoverSummary = summary;
  renderedCoverSubject = coverSubject;
  return renderCoverWell(summary);
}

function renderCoverWell(summary) {
  const subject = coverSubject;
  coverWell.className = "cover-well" + (summary.with_cover ? "" : " empty");
  coverViewModel = {
    selected: summary.total, loading: false, mixed: !!summary.distinct,
    readOnly: summary.readOnly,
    withCover: summary.with_cover, pendingArtwork:!!summary.pendingArtwork, canExport:(diskCoverSummary?.with_cover || 0) > 0, external: !!externalCover && isCoverSubjectCurrent(externalCover.subject),
    images: summary.samples.slice(0, 1),
    action(name) {
      if (!isCoverSubjectCurrent(subject) || subject !== coverSubject) return;
      if (name === "replace") chooseCover();
      else if (name === "remove") previewCoverRemove();
      else if (name === "export") exportCover();
      else if (name === "optimise") requestAnimationFrame(() => {
        if (isCoverSubjectCurrent(subject)) document.dispatchEvent(new CustomEvent('tagrex:artwork-optimiser-entry', { detail: coverWell.querySelector('.cover-edit') }));
      });
      else if (name === "external") embedExternalCover();
    },
  };
  return coverView.update(coverViewModel);
}

// Export the embedded cover of the selected files to disk (cover.<ext> next to
// each file). Read-only for the audio: no preview/apply, it just writes.
async function exportCover() {
  const paths = selectedPaths();
  if (paths.length === 0) {
    toast(t("toast.cover.selectExport"), true);
    return;
  }
  try {
    if (isRemoteWorkspaceActive()) {
      let wrote = 0, skipped = 0;
      for (const {scope, paths:files} of captureRemoteTools(paths)) {
        if (!scope.isCurrent()) return;
        const result = await scope.call('artwork.export', {paths:files, basename:'cover', overwrite:true});
        wrote += result.output_count;
        skipped += result.skipped_no_cover;
      }
      if (wrote) {
        const skipNote = skipped ? " " + t("toast.cover.skippedNote", { skipped }) : "";
        toast(t("toast.cover.exported", { files:tn("unit.coverFile", wrote) }) + skipNote);
      } else toast(t("toast.cover.noneEmbedded"), true);
      return;
    }
    const result = await invoke("export_cover", { paths, basename: "cover" });
    const wrote = result.written.length;
    const skipped = result.skipped_no_cover.length;
    if (wrote === 0) {
      toast(
        t(skipped ? "toast.cover.noneEmbedded" : "toast.cover.nothingToExport"),
        true
      );
      return;
    }
    const skipNote = skipped ? " " + t("toast.cover.skippedNote", { skipped }) : "";
    toast(t("toast.cover.exported", { files: tn("unit.coverFile", wrote) }) + skipNote);
  } catch (e) {
    toast(String(e), true);
  }
}

// ---- wire up ----
coverFileInput.addEventListener("change", onCoverChosen);
// Cover well: action buttons (delegated) + drag-and-drop embed.
coverWell.addEventListener("dragover", (e) => {
  e.preventDefault();
  coverWell.classList.add("dragover");
});
coverWell.addEventListener("dragleave", (e) => {
  if (!coverWell.contains(e.relatedTarget)) coverWell.classList.remove("dragover");
});
coverWell.addEventListener("drop", (e) => {
  e.preventDefault();
  coverWell.classList.remove("dragover");
  const file = e.dataTransfer.files[0];
  if (file) embedCoverFile(file);
});

export {
  chooseCover,
  embedCoverFile,
  embedCoverFromPath,
  embedExternalCover,
  exportCover,
  invalidateRemoteCover,
  onCoverChosen,
  previewClearTags,
  previewCoverRemove,
  refreshCoverWell,
  renderPendingCoverSummary,
};
