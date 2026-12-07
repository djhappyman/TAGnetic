import { writable } from 'svelte/store';

export type AgentConnection = {
  id: string;
  principal: string;
  name: string;
  label?: string;
  model?: string;
  state: 'active' | 'paused' | 'disconnected';
  controllable: boolean;
  tool_refresh?: boolean;
};

export type AgentWork = {
  folder?: string;
  session?: string;
  tool?: string;
  kind: 'staging' | 'saving' | 'searching' | 'preparing_artwork';
};
export type AgentWrite = { id: string; session?: string; status: string; processed: number; total: number };

export function agentJobText(write?: AgentWrite, work?: AgentWork) {
  let summary = '';
  if (write?.status === 'rolling_back') summary = 'Restoring files…';
  else if (write?.status === 'queued' || write?.status === 'preflight') summary = 'Preparing to save…';
  else if (write) summary = write.total > 0 ? `Saving ${write.processed} of ${write.total} files` : 'Saving files…';
  else if (work?.kind === 'staging') {
    switch (work.tool) {
      case 'draft.rename': summary = 'Staging file renames…'; break;
      case 'draft.artwork': summary = 'Staging artwork…'; break;
      case 'draft.transform': summary = 'Staging transformations…'; break;
      default: summary = 'Staging changes…';
    }
  } else if (work?.kind === 'saving') summary = 'Preparing to save…';
  else if (work?.kind === 'searching') summary = 'Searching…';
  else if (work?.kind === 'preparing_artwork') summary = 'Resizing artwork…';
  return summary && work?.folder ? `${summary} · ${work.folder}` : summary;
}

export const liveAgentJobs = writable<ReadonlyMap<string, string>>(new Map());

export const liveAgentConnections = writable<AgentConnection[]>([]);
export const hiddenAgentSessions = writable(new Set<string>());

export function publishAgentConnections(connections: AgentConnection[], work: AgentWork[], writes: AgentWrite[]) {
  const workBySession = new Map(work.map(job => [job.session, job]));
  const writesBySession = new Map(writes.map(job => [job.session, job]));
  liveAgentJobs.set(new Map(connections.map(({id}) =>
    [id, agentJobText(writesBySession.get(id), workBySession.get(id))])));

  liveAgentConnections.set(connections);
  hiddenAgentSessions.update(current => {
    const live = new Set(connections.map(connection => connection.id));
    return new Set([...current].filter(id => live.has(id)));
  });
}

export function setAgentVisible(id: string, visible: boolean) {
  hiddenAgentSessions.update(current => {
    const next = new Set(current);
    if (visible) next.delete(id);
    else next.add(id);
    return next;
  });
}

export function agentClientName(connection: AgentConnection) {
  if (/codex/i.test(connection.name)) return 'Codex';
  if (/open[ -]?code/i.test(connection.name)) return 'OpenCode';
  return connection.name || 'Agent';
}

export function agentDisplayName(connection: AgentConnection, savedLabel = connection.label) {
  return savedLabel && savedLabel !== 'MCP agent' ? savedLabel : agentClientName(connection);
}
