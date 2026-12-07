import type { SshConnection, SshProfile } from './ssh-connection-profiles';

export type RemoteSource = SshConnection & { profile: SshProfile };
export type RemoteTrack = {
  path: string;
  format: string;
  tags: Record<string, string>;
  unreadable?: boolean;
  duration_secs?: number | null;
};
type ScanFailure = { code: string; message: string; sessionClosed?: boolean };
export type ScanPage = {
  kind: 'page'; scanId: number; sequence: number; files: RemoteTrack[];
  scanned: number; skipped: number; done: boolean; ackRequired: boolean;
};
type ScanEvent = ScanPage
  | { kind: 'failed'; scanId: number; error: ScanFailure }
  | { kind: 'stopped'; scanId: number };
export type RemoteFolder = { path: string; name: string };
export type StudioFileKind = 'recording' | 'cue' | 'recording_or_cue';
type FolderPage = { folders: RemoteFolder[]; files?: RemoteFolder[]; nextOffset?: number | null };
type SshCore = {
  invoke<T>(command: string, args: Record<string, unknown>): Promise<T>;
  Channel: new <T>() => { onmessage: (event: T) => void };
};

export function sshCore() {
  const core = (window as Window & { __TAURI__?: { core?: SshCore } }).__TAURI__?.core;
  if (!core) throw new Error('Open the desktop app to connect over SSH.');
  return core;
}

export function sshMessage(error: unknown) {
  return error && typeof error === 'object' && 'message' in error ? String(error.message) : String(error);
}

export function sshDisconnected(error: unknown) {
  if (!error || typeof error !== 'object') return false;
  return ('sessionClosed' in error && error.sessionClosed === true) ||
    ('code' in error && error.code === 'remote.disconnected');
}

export async function disconnectRemote(connectionId: number) {
  await sshCore().invoke('ssh_remote_disconnect', { connectionId });
}

export function readRemoteTrackArtwork(connectionId: number, path: string) {
  return sshCore().invoke<{ mime: string; data_base64: string } | null>(
    'ssh_remote_track_artwork', { connectionId, path },
  );
}

type ArtworkSelectionSummary = {
  total: number;
  with_cover: number;
  distinct: boolean;
  samples: { mime: string; data_base64: string }[];
};

let artworkRequestId = 0;

export function readRemoteArtworkSelection(connectionId: number, paths: string[], total: number) {
  const core = sshCore();
  // Native uses this ordering to ignore late commands, including after a
  // development reload of this module within the same webview.
  artworkRequestId = Math.max(artworkRequestId + 1, Math.floor((performance.timeOrigin + performance.now()) * 1000));
  const request = { connectionId, requestId:artworkRequestId };
  let finished = false;
  const result = core.invoke<ArtworkSelectionSummary | null>('ssh_remote_artwork_selection', {
    ...request, selection:{paths, total},
  }).finally(() => { finished = true; });
  return {
    result,
    cancel() {
      if (finished) return;
      finished = true;
      void core.invoke('ssh_remote_artwork_selection', request).catch(() => {});
    },
  };
}

export function browseRemote(connectionId: number, path: string, offset?: number, files?: StudioFileKind) {
  return sshCore().invoke<FolderPage>('ssh_remote_browse', { connectionId, path, offset, limit: 96, ...(files ? {files} : {}) });
}

export function streamRemote(connectionId: number, path: string, receive: (event: ScanEvent) => void, fail: (error: unknown) => void) {
  const core = sshCore();
  const channel = new core.Channel<ScanEvent>();
  let scanId: number | undefined;
  let cancelled = false;
  let terminal = false;
  const stop = (id: number) => core.invoke('ssh_remote_scan_stop', { connectionId, scanId: id }).catch(() => {});
  channel.onmessage = (event) => {
    if (cancelled || terminal) return;
    scanId = event.scanId;
    terminal = event.kind !== 'page' || event.done;
    receive(event);
    if (!cancelled && event.kind === 'page' && event.ackRequired && !event.done) {
      void core.invoke<boolean>('ssh_remote_scan_ack', { connectionId, scanId: event.scanId, sequence: event.sequence })
        .then(accepted => {
          if (!accepted && !cancelled && !terminal) throw new Error('Refresh the folder to resume the remote scan.');
        }).catch(error => {
          if (cancelled || terminal) return;
          terminal = true;
          void stop(event.scanId);
          fail(error);
        });
    }
  };
  void core.invoke<number>('ssh_remote_scan_start', { connectionId, path, onEvent: channel }).then(id => {
    if (cancelled && scanId === undefined) void stop(id);
    scanId = id;
  }).catch(error => {
    if (cancelled || terminal) return;
    terminal = true;
    fail(error);
  });
  return () => {
    if (cancelled || terminal) return;
    cancelled = true;
    if (scanId !== undefined) void stop(scanId);
  };
}

export function remoteFolderPreferenceKey(profile: SshProfile) {
  const { host, user, port } = profile.target;
  return 'tagrex.sshFolders.' + JSON.stringify([profile.id, host, user ?? null, port ?? null]);
}

export function isApprovedRemoteFolder(source: RemoteSource, path: unknown): path is string {
  if (typeof path !== 'string' || path.includes('\0')) return false;
  const authority = path.match(/^(?:[A-Za-z]:\/|\/\/[^/]+\/[^/]+\/?|\/)/u)?.[0];
  if (!authority) return false;
  const tail = path.slice(authority.length);
  if (tail && tail.split('/').some(part => !part || part === '.' || part === '..')) return false;
  return source.hello.roots.some(root => path === root || path.startsWith(root.endsWith('/') ? root : root + '/'));
}

export function remoteLeaf(path: string) {
  const trimmed = path.replace(/\/$/u, '');
  return trimmed.slice(trimmed.lastIndexOf('/') + 1) || '/';
}

export function remoteParent(path: string) {
  const parent = path.slice(0, path.lastIndexOf('/')) || '/';
  return /^[A-Za-z]:$/u.test(parent) ? parent + '/' : parent;
}
