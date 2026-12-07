// The helper reviews and writes exports. Native Studio auditions a private
// read-only copy, keeping the same DSP, tool windows and playback controls.
import type { Loading, Review, Source } from './audio-split';
import { readRemoteTrackArtwork, remoteLeaf, remoteParent, sshCore } from '../lib/ssh-workbench';
import type { StudioFileKind } from '../lib/ssh-workbench';
import { currentRemoteSource, isRemoteWorkspaceActive, remoteStudioScope } from './workspace-source.js';

type Args = Record<string, unknown>;
type Native = <T>(command: string, args: Args) => Promise<T>;
type Scope = {
  connectionId: number;
  root: string;
  joinProgress: boolean;
  call<T>(tool: string, args: Args): Promise<T>;
  contains(path: string): boolean;
  isCurrent(): boolean;
  pickFiles(path: string, kind: StudioFileKind, multiple: boolean): Promise<string[] | null>;
  pickFolder(path: string, defaultName?: string): Promise<string | null>;
  revealFolder(path: string): void;
};
type Opening = {
  scope: Scope;
  request: string;
  progress: Loading | null;
  cancelled: boolean;
};
type OpenStatus = {
  phase: 'opening' | 'complete' | 'failed' | 'cancelled';
  source?: Source;
  progress?: Loading;
  message?: string;
};
type Recording = { remote: Source; local: Source; copy: string; scope: Scope };
type OutputAudition = { requestId: string; nativeId?: string };
type Reviewed = { scope: Scope; remoteId: string; inputs: Args; convert: boolean; nativeId?: string; output?: OutputAudition };

const recordings = new Map<string, Recording>();
const openings = new Map<string, Opening>();
const reviews = new Map<string, Reviewed>();
const wait = () => new Promise(resolve => setTimeout(resolve, 160));
const scope = (path?: string) => remoteStudioScope(path) as Scope | undefined;
const field = (args: Args, key: string) => typeof args[key] === 'string' ? args[key] as string : '';

function scopedInputs(current: Scope, paths: unknown): Args {
  if (!current.isCurrent()) throw new Error('The SSH Studio workspace is unavailable.');
  if (!Array.isArray(paths) || !paths.length) return {};
  const roots = new Set<string>();
  for (const path of paths) {
    const origin = typeof path === 'string' ? scope(path) : undefined;
    if (!origin?.isCurrent() || origin.connectionId !== current.connectionId || !origin.contains(path)) {
      throw new Error('Open the SSH folders with the selected recordings first.');
    }
    roots.add(origin.root);
  }
  if (roots.size === 1 && roots.has(current.root)) return {};
  if (!currentRemoteSource()?.hello.capabilities.includes('studio.workspace_inputs')) {
    throw new Error('Update the TAGnetic SSH helper to use recordings from multiple workspaces.');
  }
  return {roots:[...roots]};
}

function clipInputs(current: Scope, clips: unknown): Args {
  return scopedInputs(current, Array.isArray(clips) ? clips.map(clip => clip?.path) : undefined);
}

async function copyForAudition(opening: Opening, source: Source, native: Native) {
  const release = () => native('ssh_remote_release_studio_file', { requestId: opening.request });
  const progress = new (sshCore().Channel)<{ received: number; total: number }>();
  progress.onmessage = update => {
    const scannedFrames = Math.round(source.frames * update.received / update.total);
    const overview = (source.overview ?? []).slice(0, Math.ceil((source.overview?.length ?? 0) * update.received / update.total / 2) * 2);
    opening.progress = { frames: source.frames, sampleRate: source.sampleRate, scannedFrames, overview };
  };
  let nativeSource: Source | undefined;
  try {
    const path = await native<string>('ssh_remote_prepare_studio_file', {
      connectionId: opening.scope.connectionId,
      root: opening.scope.root,
      sourceId: source.id,
      requestId: opening.request,
      sourceName: source.path,
      progress,
    });
    if (opening.cancelled) throw new Error('Opening the recording was stopped.');
    nativeSource = await native<Source>('audio_split_open', { path, requestId: opening.request });
    if (opening.cancelled || nativeSource.frames !== source.frames || nativeSource.sampleRate !== source.sampleRate) {
      throw new Error('The Studio recording changed while loading. Open it again.');
    }
    recordings.set(nativeSource.id, { remote: source, local: nativeSource, copy: opening.request, scope: opening.scope });
    return { ...source, id: nativeSource.id };
  } catch (error) {
    if (nativeSource) await native('audio_split_close', { id: nativeSource.id }).catch(() => {});
    await release().catch(() => {});
    throw error;
  }
}

async function openRemote(current: Scope, args: Args, native: Native, join: boolean) {
  if (!current.isCurrent()) throw new Error('The SSH Studio workspace is unavailable.');
  const request = field(args, 'requestId');
  const opening: Opening = { scope: current, request, progress: null, cancelled: false };
  openings.set(request, opening);
  let source: Source | undefined;
  try {
    const clips = {clips:args.clips, sampleRate:args.sampleRate, channels:args.channels,
      ...(join ? clipInputs(current, args.clips) : {})};
    if (join && !current.joinProgress) {
      source = await current.call<Source>('studio.join_open', {
        ...clips,
      });
    } else {
      if (join) await current.call('studio.join_start', {id:request, ...clips});
      else await current.call('studio.open_start', {id:request, path:args.path});
      for (;;) {
        if (opening.cancelled) throw new Error('Opening the recording was stopped.');
        const status = await current.call<OpenStatus>('studio.open_status', { id: request });
        if (status.phase === 'complete' && status.source) { source = status.source; break; }
        if (status.phase !== 'opening') throw new Error(status.message || 'Could not open the server recording.');
        opening.progress = status.progress ?? null;
        await wait();
      }
    }
    return await copyForAudition(opening, source, native);
  } catch (error) {
    if (source) await current.call('studio.close', { id: source.id }).catch(() => {});
    throw error;
  } finally {
    openings.delete(request);
  }
}

async function stopConvertAudition(entry: Reviewed, native: Native) {
  const output = entry.output;
  if (!output) return;
  entry.output = undefined;
  if (output.nativeId) await native('audio_split_close', {id:output.nativeId}).catch(() => {});
  else await native('audio_split_cancel_open', {requestId:output.requestId}).catch(() => {});
  await native('ssh_remote_release_studio_file', {requestId:output.requestId}).catch(() => {});
}

async function auditionConvert(entry: Reviewed, args: Args, native: Native) {
  const current = entry.scope;
  if (!current.isCurrent()) throw new Error('Open a review from the current SSH workspace.');
  if (!currentRemoteSource()?.hello.capabilities.includes('studio.convert_audition')) {
    throw new Error('Update the TAGnetic helper to listen to Convert previews.');
  }
  const previous = stopConvertAudition(entry, native);
  const requestId = crypto.getRandomValues(new Uint32Array(4)).join('-');
  const output: OutputAudition = {requestId};
  entry.output = output;
  const stillCurrent = () => entry.output === output && current.isCurrent();
  const progress = new (sshCore().Channel)<{ received: number; total: number }>();
  progress.onmessage = () => {};
  let opened: Source | undefined;
  try {
    await previous;
    if (!stillCurrent()) return;
    const path = await native<string>('ssh_remote_prepare_studio_file', {
      connectionId: current.connectionId,
      root: current.root,
      sourceId: entry.remoteId,
      requestId,
      sourceName: 'Preview.flac',
      outputIndex: args.index,
      progress,
    });
    if (!stillCurrent()) return;
    opened = await native<Source>('audio_split_open', {path, requestId});
    if (!stillCurrent()) return;
    output.nativeId = opened.id;
    await native('audio_split_transport', {id:opened.id, action:'play', sequence:args.sequence});
  } catch (reason) {
    if (stillCurrent()) throw reason;
  } finally {
    if (!stillCurrent()) {
      if (entry.output === output) entry.output = undefined;
      if (opened) await native('audio_split_close', {id:opened.id}).catch(() => {});
      await native('ssh_remote_release_studio_file', {requestId}).catch(() => {});
    }
  }
}

export function runRemoteAudioCommand<T>(action: string, args: Args, native: Native): Promise<T> | undefined {
  const id = field(args, 'id');
  const recording = recordings.get(id);
  const reviewed = reviews.get(id);
  const opening = openings.get(field(args, 'requestId'));
  const request = action === 'preview' ? args.request as Args : undefined;
  const source = request ? recordings.get(field(request, 'sessionId')) : undefined;
  const current = recording?.scope || reviewed?.scope || source?.scope || opening?.scope ||
    scope(action === 'open' ? field(args, 'path') : undefined);
  if (!current) {
    if (!isRemoteWorkspaceActive() || ['close', 'cancel_open'].includes(action)) return;
    if (action === 'loading') return Promise.resolve(null as T);
    return Promise.reject(new Error('Open the recording in a connected SSH workspace.'));
  }
  const remoteId = reviewed?.remoteId || id;
  const call = <R>(tool: string, params: Args) => current.call<R>('studio.' + tool, params);
  const doRemote = async (): Promise<unknown> => {
    switch (action) {
      case 'open':
        return openRemote(current, args, native, false);
      case 'join_open':
        return openRemote(current, args, native, true);
      case 'loading':
        return openings.get(field(args, 'requestId'))?.progress ?? null;
      case 'cancel_open': {
        const requestId = field(args, 'requestId');
        const opening = openings.get(requestId);
        if (!opening) return native('audio_split_cancel_open', args);
        opening.cancelled = true;
        await Promise.allSettled([
          native('ssh_remote_release_studio_file', {requestId}),
          native('audio_split_cancel_open', {requestId}),
          call('open_cancel', {id:requestId}),
        ]);
        return;
      }
      case 'join_inspect':
        return call('join_inspect', {paths:args.paths, ...scopedInputs(current, args.paths)});
      case 'join_measure':
      case 'join_trim':
        return call(action, {clips:args.clips, ...clipInputs(current, args.clips)});
      case 'close': {
        if (reviewed) return stopConvertAudition(reviewed, native);
        if (!recording) return native('audio_split_close', args);
        recordings.delete(id);
        await native('audio_split_close', args);
        await Promise.allSettled([
          native('ssh_remote_release_studio_file', {requestId:recording.copy}),
          call('close', {id:recording.remote.id}),
        ]);
        return;
      }
      case 'peaks':
        return recording ? call('peaks', {id:recording.remote.id, start:args.start, end:args.end,
          bins:args.bins, clip_index:args.clipIndex, stereo:args.stereo, energy:args.energy}) : native('audio_split_peaks', args);
      case 'cue':
        if (!recording) return native('audio_split_cue', args);
        assertStudioFile(current, field(args, 'path'));
        return call('import_cue', {id:recording.remote.id, path:args.path, encoding:args.encoding});
      case 'write_cue':
      case 'join_write_cue':
        if (!recording) throw new Error('Open a recording from this SSH connection first.');
        return call(action, {id:recording.remote.id, path:args.path,
          export_id:reviews.get(field(args, 'exportId'))?.remoteId ?? args.exportId,
          segments:args.segments, tags:args.tags});
      case 'eq_match':
        if (!recording) return native('audio_split_eq_match', args);
        assertStudioFile(current, field(args, 'reference'));
        return call('eq_match', {id:recording.remote.id, range:args.range, reference:args.reference});
      case 'preview': {
        if (!current.isCurrent()) throw new Error('The SSH Studio workspace is unavailable.');
        const request = args.request as Args;
        const source = recordings.get(field(request, 'sessionId'));
        const inputs = source ? {} : scopedInputs(current, request.sources);
        const artworkPath = field(request, 'artworkPath');
        const artwork = artworkPath && !current.contains(artworkPath)
          ? await native<{ data_base64: string }>('read_cover_image', {path:artworkPath}) : undefined;
        const review = await call<Review>('preview', { ...request, ...inputs,
          sessionId: source?.remote.id,
          destination: request.destination || current.root,
          artworkPath: artwork ? undefined : artworkPath || undefined,
          artworkData: artwork?.data_base64,
        });
        const reviewId = 'ssh-review-' + crypto.getRandomValues(new Uint32Array(4)).join('-');
        const entry: Reviewed = {scope: current, remoteId: review.id, inputs, convert: !source};
        reviews.set(reviewId, entry);
        if (source) {
          try {
            const cache = source.local.path.replace(/[/\\][^/\\]+$/, '');
            const audition = await native<Review>('audio_split_preview', {request:{ ...request,
              sources:[], artworkPath:undefined, saveMode:'folder', backupDirectory:undefined, destination:cache,
            }});
            entry.nativeId = audition.id;
          } catch {
            // The server review is still usable if the native output preview
            // cannot be prepared in the private local audition directory.
          }
        }
        return {...review, id:reviewId};
      }
      case 'export': {
        await call('export', {id:remoteId});
        for (;;) {
          const update = await call<{phase: string; result?: unknown; message?: string}>('progress', {id:remoteId});
          if (update.phase === 'complete') return update.result;
          if (update.phase === 'failed') throw new Error(update.message || 'The server export failed.');
          await wait();
        }
      }
      case 'progress': {
        const update = await call<{ phase: string; completed?: number; total?: number }>('progress', {id:remoteId});
        return {completed:0,total:0,...update};
      }
      case 'cancel':
        if (reviewed) {
          await stopConvertAudition(reviewed, native);
          try {
            await call('cancel', {id:remoteId});
          } finally {
            if (reviewed.nativeId) await native('audio_split_cancel', {id:reviewed.nativeId}).catch(() => {});
            if (args.discard) reviews.delete(id);
          }
        }
        return;
      case 'audition_output':
        if (!reviewed) throw new Error('This output is not ready to audition.');
        if (reviewed.nativeId) return native('audio_split_audition_output', {...args,id:reviewed.nativeId});
        if (!reviewed.convert) throw new Error('This output is not ready to audition.');
        return auditionConvert(reviewed, args, native);
      case 'undo_replacement':
        return call('undo_replacement', {id:remoteId});
      case 'reveal': {
        const target = await call<{path:string}>('published_folder', {id:remoteId, ...reviewed?.inputs});
        return () => current.revealFolder(target.path);
      }
      case 'status':
        return native('audio_split_status', {...args, id:reviewed?.output?.nativeId || reviewed?.nativeId || id});
      case 'can_add':
        return Boolean(reviewed);
      default:
        return native('audio_split_' + action, args);
    }
  };
  return doRemote() as Promise<T>;
}

export function forgetRemoteStudioReview(id: string) {
  reviews.delete(id);
}

function assertStudioFile(current: Scope, path: string) {
  if (!path || !current.isCurrent() || !current.contains(path)) {
    throw new Error('Choose a file from the current SSH workspace.');
  }
}

export function chooseRemoteStudioFiles(
  kind: StudioFileKind, multiple: boolean, defaultFolder: string, recordingId?: string,
): Promise<string[] | null> | undefined {
  const current = recordingId ? recordings.get(recordingId)?.scope : scope();
  if (!current && !isRemoteWorkspaceActive()) return;
  return (async () => {
    if (!current?.isCurrent()) throw new Error('Open a writable SSH music folder first.');
    if (!currentRemoteSource()?.hello.capabilities.includes('studio.browse_files')) {
      throw new Error('Update the TAGnetic helper to choose files in Audio Studio.');
    }
    if (recordingId && !document.hasFocus()) {
      const tauri = (window as Window & {
        __TAURI__?: { window?: { getCurrentWindow(): { setFocus(): Promise<void> } } };
      }).__TAURI__;
      await tauri?.window?.getCurrentWindow().setFocus().catch(() => {});
      if (!current.isCurrent()) return null;
    }
    const selected = await current.pickFiles(defaultFolder, kind, multiple);
    if (!selected) return null;
    if (multiple) scopedInputs(current, selected);
    else for (const path of selected) assertStudioFile(current, path);
    return selected;
  })();
}

function remoteStudioPickerScope(recordingId?: string) {
  return recordingId ? recordings.get(recordingId)?.scope : scope();
}

export function chooseRemoteStudioFolder(currentPath: string, recordingId?: string) {
  const current = remoteStudioPickerScope(recordingId);
  if (current?.isCurrent()) return current.pickFolder(currentPath);
  if (isRemoteWorkspaceActive()) return Promise.reject(new Error('Open a writable SSH workspace to choose a folder.'));
}

export function chooseRemoteStudioCue(defaultPath: string, recordingId?: string) {
  const current = remoteStudioPickerScope(recordingId);
  if (current?.isCurrent()) return current.pickFolder(remoteParent(defaultPath), remoteLeaf(defaultPath));
  if (isRemoteWorkspaceActive()) return Promise.reject(new Error('Open a writable SSH workspace to save a CUE sheet.'));
}

export function remoteStudioRecovery(recordingId?: string) {
  return remoteStudioPickerScope(recordingId)?.call<{path: string}>('studio.recovery_location', {});
}

export async function remoteRecordingCover(path: string) {
  const current = scope(path);
  if (!current) return isRemoteWorkspaceActive() ? '' : undefined;
  if (!current.contains(path)) return '';
  const image = await readRemoteTrackArtwork(current.connectionId, path);
  return image?.data_base64 ? `data:${image.mime};base64,${image.data_base64}` : '';
}
