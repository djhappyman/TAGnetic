import { writable } from 'svelte/store';
import { isSshPalette, legacySshPalette, SSH_PALETTES, type SshPalette } from '../js/ssh-appearance.js';

export type SshTarget = { host: string; user?: string; port?: number };
export type SshProfile = { id: string; name: string; palette: SshPalette; customAccent?: string; rememberPassword?: boolean; target: SshTarget };
export type SshConnection = {
  connectionId: number;
  hello: { protocol: number; version: string; roots: string[]; capabilities: string[]; homeFallback?: boolean };
  helper?: { managed: boolean; updateAvailable?: string };
};

const STORAGE_KEY = 'tagrex.sshProfiles';
const palettes = Object.keys(SSH_PALETTES) as SshPalette[];
const sshLabel = /^[A-Za-z0-9_][A-Za-z0-9_.-]*$/u;

function normalizeHost(value: string) {
  const host = value.trim().replace(/^\[([^\]]+)\]$/u, '$1');
  if (host.length > 253) return '';
  if (sshLabel.test(host)) return host;
  if (!host.includes(':') || !/^[0-9A-Fa-f:.]+$/u.test(host)) return '';
  try {
    return new URL(`http://[${host}]/`).hostname.slice(1, -1);
  } catch {
    return '';
  }
}

export function suggestedPalette(count: number) {
  return palettes[count % palettes.length];
}

export function createSshProfile(fields: {
  id?: string; name: string; palette?: SshPalette; customAccent?: string; primary?: string;
  rememberPassword?: boolean; host: string; user: string; port: string;
}): SshProfile {
  const host = normalizeHost(fields.host);
  const name = fields.name.trim() || host;
  const user = fields.user.trim();
  const portText = fields.port.trim();
  const port = portText ? Number(portText) : undefined;
  if (!host) throw new Error('Enter an SSH host or alias.');
  if (user && (user.length > 128 || !sshLabel.test(user))) {
    throw new Error('Enter a valid SSH username.');
  }
  if (port !== undefined && (!/^\d+$/.test(portText) || port < 1 || port > 65535)) {
    throw new Error('Enter a port between 1 and 65535.');
  }
  const customAccent = fields.customAccent ?? fields.primary;
  if (customAccent !== undefined && (typeof customAccent !== 'string' || !/^#[0-9a-f]{6}$/iu.test(customAccent))) {
    throw new Error('Choose a valid custom accent.');
  }
  const palette = fields.palette ?? (fields.primary ? legacySshPalette(fields.primary) : 'petrol');
  if (!isSshPalette(palette)) throw new Error('Choose a server palette.');
  return {
    id: fields.id ?? crypto.getRandomValues(new Uint32Array(4)).join('-'),
    name,
    palette,
    ...(customAccent ? { customAccent: customAccent.toLowerCase() } : {}),
    ...(fields.rememberPassword === true ? { rememberPassword: true } : {}),
    target: { host, ...(user ? { user } : {}), ...(port === undefined ? {} : { port }) },
  };
}

function readProfiles(): SshProfile[] {
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '[]');
    if (!Array.isArray(stored)) return [];
    return stored.flatMap(entry => {
      if (typeof entry?.id !== 'string' || !entry.id) return [];
      try {
        return [createSshProfile({
          id: entry.id,
          name: entry.name,
          palette: entry.palette,
          customAccent: entry.customAccent,
          primary: entry.palette === undefined ? entry.primary : undefined,
          rememberPassword: entry.rememberPassword,
          host: entry.target.host,
          user: entry.target.user ?? '',
          port: String(entry.target.port ?? ''),
        })];
      } catch {
        return [];
      }
    });
  } catch {
    return [];
  }
}

const store = writable(readProfiles());
export const sshProfiles = { subscribe: store.subscribe };

export function saveSshProfile(profile: SshProfile) {
  const saved = createSshProfile({
    id: profile.id,
    name: profile.name,
    palette: profile.palette,
    customAccent: profile.customAccent,
    rememberPassword: profile.rememberPassword,
    host: profile.target.host,
    user: profile.target.user ?? '',
    port: String(profile.target.port ?? ''),
  });
  store.update(list => {
    const index = list.findIndex(entry => entry.id === saved.id);
    const profiles = index === -1 ? [...list, saved] : list.map(entry => entry.id === saved.id ? saved : entry);
    localStorage.setItem(STORAGE_KEY, JSON.stringify(profiles));
    return profiles;
  });
}
