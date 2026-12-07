// BPM detection (#536): measure the tempo of the selected files from the audio
// and stage it in the BPM field, through the ordinary preview/apply/undo path.
//
// The measuring takes seconds a file, so it runs in the backend while the window
// stays usable. The toolbar button is one toggling slot, like the online search
// (#111): it starts a run, and while one is going it is a Stop that ends it at
// the current file, staging what was measured before. The shared activity
// card tracks its progress and offers the same Stop action.
//
// Settings can switch the whole thing off (#538), which hides the button; the
// shortcut presses the button, so it goes quiet with it.
import { el, report, toast } from "./dom.js";
import { invoke } from "./invoke.js";
import {
  captureRemoteTools, currentRemoteSource, isRemoteWorkspaceActive, isWorkspaceSourceSwitching,
} from "./workspace-source.js";
import { t, tn } from "./i18n.js";
import { beginBackgroundActivity } from './staged-activity.js';
import { hooks } from "./hooks.js";
import { applyColumns } from "./columns.js";
import { liveInputRevision } from "./live-preview.js";
import {
  captureSelection,
  isSelectionCurrent,
  previewPlan,
  selectedPaths,
  savedSettings,
  setPreviewPlan,
  setPreviewSource,
  visibleColumns,
} from "./state.js";

const EVENT = "tagrex://bpm-progress";
const button = el("detect-bpm");

let running = false;
let stopping = false;
let operationRevision = 0;
let activeRun = 0;
let activity = null;
let remoteRun = null;

// Title and label come from here rather than from data-i18n attributes: they
// change with the run, and a language switch would otherwise put the idle text
// back on a Stop button (#287).
function paintButton() {
  button.classList.toggle("busy", running);
  button.disabled = stopping;
  button.title = running ? t("toolbar.detectBpmStop") : t("toolbar.detectBpmTitle");
  button.setAttribute("aria-label", running ? t("toolbar.detectBpmStop") : t("toolbar.detectBpm"));
}

function paintProgress(done, total, path) {
  if (stopping) return;
  const filename = path?.split(/[\\/]/).pop();
  const count = t('bpm.progress', { done, total });
  activity?.progress(total > 0 ? Math.min(99, Math.round(done / total * 100)) : null,
    filename ? `${count} · ${filename}` : count);
}

// The report after a run (#558): what was staged as the headline, then a line
// for each other thing worth knowing. Stopping and skipped mixes are fine;
// no steady beat and files that would not decode need a look.
function reportRun(result, total) {
  const staged = result.plan.changes.length;
  report(staged ? t("toast.bpm.staged", { files: tn("unit.file", staged) }) : t("toast.bpm.unchanged"), [
    result.cancelled && { text: t("toast.bpm.stopped", { done: result.analysed, total }) },
    result.too_long && { text: tn("toast.bpm.tooLong", result.too_long) },
    result.no_tempo && { text: tn("toast.bpm.noTempo", result.no_tempo), problem: true },
    result.failed.length && { text: tn("toast.bpm.failed", result.failed.length), problem: true },
  ]);
}

// Stop the run at the current file, keeping what was measured. From the button
// and from Escape (#539).
export function stopBpm() {
  if (!running || stopping) return;
  stopping = true;
  paintButton();
  activity?.stopping(t('bpm.stopping'), '');
  const cancel = remoteRun ? remoteRun.cancel() : invoke('cancel_detect_bpm', {});
  void cancel.catch(error => toast(String(error), true));
}

export function bpmRunning() {
  return running;
}

// Invalidate before a folder-open request replaces the track list. Wait for the
// old run to settle before allowing another to reset native cancellation state.
export function invalidateBpm() {
  operationRevision++;
  stopBpm();
}

function analyseRemoteTempo(paths) {
  let activeJob;
  let cancelled = false;
  const options = {
    floor: Number(savedSettings.bpm_floor) || 0,
    max_minutes: Number(savedSettings.bpm_max_minutes ?? 20) || 0,
  };

  function cancelJob() {
    if (activeJob?.id) {
      const {call, id} = activeJob;
      return activeJob.cancel ??= call({action:'cancel', job:id});
    }
  }

  async function analyseFolder(scope, folderPaths, current, processed) {
    const call = args => scope.call('analysis.bpm', args);
    const job = {call};
    activeJob = job;
    let terminal = false;
    try {
      job.id = (await call({paths:folderPaths, options})).job;
      if (cancelled && current()) await cancelJob();
      while (current() && scope.isCurrent()) {
        const status = await call({action:'status', job:job.id});
        if (status.status === 'running') {
          if (current()) paintProgress(processed + status.processed, paths.length);
          await new Promise(resolve => setTimeout(resolve, 180));
          continue;
        }
        terminal = true;
        if (status.status !== 'complete' && status.status !== 'cancelled') {
          throw new Error('The SSH tempo analysis failed.');
        }
        const detected = [...status.detected];
        for (let offset = status.next_offset; offset != null && current(); ) {
          const page = await call({action:'status', job:job.id, offset});
          detected.push(...page.detected);
          offset = page.next_offset;
        }
        return {status, detected};
      }
    } finally {
      activeJob = undefined;
      if (job.id) {
        const discard = () => call({action:'discard', job:job.id})
          .catch(() => call({action:'cancel', job:job.id}).catch(() => {}));
        if (terminal) await call({action:'release', job:job.id}).catch(discard);
        else await discard();
      }
    }
  }

  return {
    async cancel() {
      cancelled = true;
      await cancelJob();
    },
    async run(current) {
      const result = {drafts:[], cancelled:false, analysed:0, too_long:0, no_tempo:0, failed:{length:0}};
      for (const folder of captureRemoteTools(paths)) {
        if (cancelled || !current() || !folder.scope.isCurrent()) break;
        const analysed = await analyseFolder(folder.scope, folder.paths, current, result.analysed);
        if (!analysed || !current()) break;
        const {status, detected} = analysed;
        result.analysed += status.processed;
        result.too_long += status.skipped;
        result.no_tempo += status.no_tempo;
        result.failed.length += status.errors;
        cancelled ||= status.status === 'cancelled';

        const values = new Map(detected.map(row => [row.path, String(row.bpm)]));
        const edits = folder.paths.filter(path => values.has(path))
          .map(path => ({path, field:'bpm', value:values.get(path)}));
        if (edits.length) result.drafts.push({scope:folder.scope, edits});
        paintProgress(result.analysed, paths.length);
      }
      result.cancelled = cancelled;
      return result;
    },
  };
}

async function stageRemoteTempo(drafts) {
  if (drafts.some(({scope}) => !scope.isCurrent())) throw new Error('The SSH workspace changed during tempo analysis.');
  const staged = await Promise.allSettled(drafts.map(async ({scope, edits}) => {
    const plan = await scope.prepare('draft.create', {paths:edits.map(edit => edit.path), edits});
    const values = new Map(edits.map(edit => [edit.path, edit.value]));
    return (plan?.changes ?? []).filter(change => values.has(change.path) &&
      change.tag_changes.some(field => field.field === 'bpm' && field.new === values.get(change.path)));
  }));
  const failure = staged.find(entry => entry.status === 'rejected');
  return {
    changes: staged.flatMap(entry => entry.status === 'fulfilled' ? entry.value : []),
    failure,
  };
}

async function detectBpm() {
  if (isWorkspaceSourceSwitching()) return;
  if (running) {
    stopBpm();
    return;
  }
  const paths = selectedPaths();
  if (paths.length === 0) {
    toast(t("toast.bpm.select"), true);
    return;
  }
  const source = currentRemoteSource();
  if (isRemoteWorkspaceActive() && !source) {
    toast('Connect to the SSH server to analyse tempo.', true);
    return;
  }
  const run = ++operationRevision;
  activeRun = run;
  const subject = captureSelection();
  const inputRevision = liveInputRevision();
  const startingPlan = previewPlan;
  remoteRun = source ? analyseRemoteTempo(paths) : null;
  const sameSubject = () => run === operationRevision && !isWorkspaceSourceSwitching() && currentRemoteSource() === source &&
    isSelectionCurrent(subject) && liveInputRevision() === inputRevision;
  const current = () => sameSubject() && previewPlan === startingPlan;
  running = true;
  stopping = false;
  paintButton();
  activity = beginBackgroundActivity({ title: t('toolbar.detectBpm'), stop: stopBpm });
  paintProgress(0, paths.length);
  const events = window.__TAURI__ && window.__TAURI__.event;
  let unlisten = null, outcome = null, title, detail;
  try {
    if (remoteRun) {
      const {drafts, ...result} = await remoteRun.run(current);
      if (!current()) return;
      const {changes, failure} = await stageRemoteTempo(drafts);
      if (!sameSubject()) return;
      if (changes.length && !visibleColumns.includes('bpm')) applyColumns([...visibleColumns, 'bpm']);
      if (!failure || changes.length) reportRun({...result, plan:{changes}}, paths.length);
      if (failure) {
        outcome = 'error';
        title = t('toolbar.detectBpm');
        detail = String(failure.reason);
      } else {
        outcome = result.cancelled ? 'cancelled' : 'success';
        title = changes.length ? t('toast.bpm.staged', { files: tn('unit.file', changes.length) }) : t('toast.bpm.unchanged');
        if (result.cancelled) detail = t('toast.bpm.stopped', { done:result.analysed, total:paths.length });
      }
      return;
    }
    unlisten = events
      ? await events.listen(EVENT, (e) => { if (current()) paintProgress(e.payload.done, e.payload.total, e.payload.path); })
      : null;
    if (!current()) return;
    const result = await invoke("detect_bpm", { paths });
    if (!current()) return;
    // A run that measured nothing new leaves whatever is staged alone.
    if (result.plan.changes.length || !previewPlan) {
      // The diff shows a change in the column of its field, and a BPM column
      // the table does not have would leave the preview with nothing in it. It
      // stays afterwards, like any column picked in the menu.
      if (result.plan.changes.length && !visibleColumns.includes("bpm")) {
        applyColumns([...visibleColumns, "bpm"]);
      }
      setPreviewPlan(result.plan);
      setPreviewSource("bpm");
      hooks.renderPreview(previewPlan);
    }
    reportRun(result, paths.length);
    const staged = result.plan.changes.length;
    title = staged ? t('toast.bpm.staged', { files: tn('unit.file', staged) }) : t('toast.bpm.unchanged');
    if (result.cancelled) detail = t('toast.bpm.stopped', { done: result.analysed, total: paths.length });
    outcome = result.cancelled ? 'cancelled' : 'success';
  } catch (e) {
    if (current()) { outcome = 'error'; title = t('toolbar.detectBpm'); detail = String(e); }
  } finally {
    if (unlisten) unlisten();
    if (activeRun !== run) return;
    activeRun = 0;
    remoteRun = null;
    running = false;
    stopping = false;
    activity?.finish(outcome, title, detail);
    activity = null;
    paintButton();
  }
}

export function retranslateBpm() {
  paintButton();
}

export function setBpmEnabled(on) {
  button.hidden = !on;
}

button.addEventListener("click", detectBpm);
paintButton();
invoke("load_settings", {})
  .then((settings) => setBpmEnabled(!settings || settings.bpm_detection !== false))
  .catch(() => {});
