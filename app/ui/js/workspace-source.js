let remoteActive = false;
let sourceSwitching = false;
let localWorkspace = null;

export function registerLocalWorkspace(controller) {
  localWorkspace = controller;
}

export function isSourceSwitchBlocked() {
  return !localWorkspace || localWorkspace.isBusy() || Boolean(document.querySelector(
    '#settings:not([hidden]), .modal-backdrop:not([hidden]), [data-slot="dialog-content"][data-state="open"], dialog[open]',
  ));
}

export function setRemoteWorkspaceActive(active) {
  if (active && !remoteActive) localWorkspace?.saveView();
  if (active === remoteActive) return;
  remoteActive = active;
  notifyWorkspaceSource();
}

export function isRemoteWorkspaceActive() {
  return remoteActive;
}

function notifyWorkspaceSource() {
  document.dispatchEvent(new Event('tagrex:workspace-source'));
}

export function beginWorkspaceSourceSwitch() {
  if (sourceSwitching) throw new Error('A workspace switch is already in progress.');
  sourceSwitching = true;
  notifyWorkspaceSource();
  let released = false;
  return () => {
    if (released) return;
    released = true;
    sourceSwitching = false;
    notifyWorkspaceSource();
  };
}

export function isWorkspaceSourceSwitching() {
  return sourceSwitching;
}

export function showWorkspaceSource(source, adapter) {
  localWorkspace?.showSource(source, adapter);
}

export function currentRemoteSource() {
  return localWorkspace?.remoteSource();
}

export function remoteTaggingAvailable() {
  return Boolean(localWorkspace?.canEditRemote?.());
}

export function stageRemoteTagEdits(edits) {
  localWorkspace?.stageRemoteTagEdits?.(edits);
}

export function prepareRemoteDraft(tool, args, isCurrent) {
  return localWorkspace?.prepareRemoteDraft?.(tool, args, isCurrent);
}

export function remoteStudioScope(path) {
  return localWorkspace?.remoteStudioScope?.(path);
}

export function captureRemoteTool(path) {
  return localWorkspace?.captureRemoteTool?.(path);
}

export function captureRemoteTools(paths) {
  const folders = new Map();
  for (const path of paths) {
    const scope = captureRemoteTool(path);
    if (!scope) throw new Error('Open the approved SSH folder for every selected track.');
    // Each approved root has its own stable call function and staging queue.
    if (!folders.has(scope.call)) folders.set(scope.call, {scope, paths:[]});
    folders.get(scope.call).paths.push(path);
  }
  return [...folders.values()];
}

export function callRemoteTool(tool, args) {
  if (!localWorkspace?.remoteTool) throw new Error('The SSH workspace is unavailable.');
  return localWorkspace.remoteTool(tool, args);
}

export function pickWorkspaceFolder(connectionId, path, append) {
  localWorkspace?.pickFolder(connectionId, path, append);
}

export function publishWorkspaceRows(connectionId, rows, progress) {
  localWorkspace?.receiveRows(connectionId, rows, progress);
}

export function markWorkspaceDisconnected(connectionId) {
  localWorkspace?.disconnected(connectionId);
  document.dispatchEvent(new CustomEvent('tagrex:remote-disconnected', { detail: connectionId }));
}

export function prepareWorkspaceSourceSwitch() {
  return localWorkspace.prepareSourceSwitch();
}

export async function crossfadeWorkspaceSource(update) {
  if (!document.startViewTransition || !document.hasFocus() || matchMedia('(prefers-reduced-motion: reduce)').matches) {
    await update();
    return;
  }

  let committed;
  const commit = () => committed ??= Promise.resolve().then(update);
  const transition = document.startViewTransition(commit);
  void transition.ready.catch(() => {});
  let fallback;
  const withoutSnapshot = new Promise(resolve => {
    fallback = setTimeout(() => {
      if (!committed) transition.skipTransition();
      resolve(commit());
    }, 48);
  });

  try {
    await Promise.race([transition.updateCallbackDone.catch(commit), withoutSnapshot]);
  } finally {
    clearTimeout(fallback);
  }
}
