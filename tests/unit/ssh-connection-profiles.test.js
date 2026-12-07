import assert from 'node:assert/strict';
import test from 'node:test';
import { get } from 'svelte/store';

const stored = new Map();
Object.defineProperty(globalThis, 'localStorage', {
  value: {
    getItem(key) { return stored.get(key) ?? null; },
    setItem(key, value) { stored.set(key, value); },
  },
});

const { createSshProfile, saveSshProfile, sshProfiles } = await import('../../app/ui/lib/ssh-connection-profiles.ts');

const fields = {
  name: ' Archive ',
  host: ' archive-lan ',
  user: ' ',
  port: ' ',
  primary: '#A34F68',
};

test('saved SSH aliases keep configuration defaults and exclude credentials', async () => {
  const profile = createSshProfile({ ...fields, rememberPassword: true });
  saveSshProfile({
    ...profile,
    password: 'test-password',
    target: { ...profile.target, password: 'test-password', identityKey: 'test-key' },
  });
  assert.deepEqual(get(sshProfiles), [{
    id: profile.id, name: 'Archive', palette: 'oxblood', customAccent: '#a34f68', rememberPassword: true, target: { host: 'archive-lan' },
  }]);
  assert(!JSON.stringify([...stored.values()]).includes('test-password'));
  assert(!JSON.stringify([...stored.values()]).includes('test-key'));

  saveSshProfile(createSshProfile({ ...fields, id: profile.id, name: 'Releases', port: '2222' }));
  const reloaded = await import('../../app/ui/lib/ssh-connection-profiles.ts?reopened');
  assert.deepEqual(get(reloaded.sshProfiles), [{
    id: profile.id, name: 'Releases', palette: 'oxblood', customAccent: '#a34f68', target: { host: 'archive-lan', port: 2222 },
  }]);
});

test('rejects SSH option-shaped destinations and malformed ports', () => {
  assert.throws(() => createSshProfile({ ...fields, host: '-oProxyCommand' }), /SSH host/);
  assert.throws(() => createSshProfile({ ...fields, user: '-l' }), /username/);
  assert.throws(() => createSshProfile({ ...fields, port: '1e3' }), /port/);
  assert.throws(() => createSshProfile({ ...fields, port: '65536' }), /port/);
  assert.throws(() => createSshProfile({ ...fields, host: '.host' }), /SSH host/);
  assert.equal(createSshProfile({ ...fields, host: '[2001:db8::1]' }).target.host, '2001:db8::1');
  assert.equal(createSshProfile({ ...fields, name: '' }).name, 'archive-lan');
});

test('legacy SSH colors reload as a compatible palette and custom accent', async () => {
  const previous = stored.get('tagrex.sshProfiles');
  stored.set('tagrex.sshProfiles', JSON.stringify([{
    id: 'legacy', name: 'Archive', primary: '#e76300', target: { host: 'archive-lan' },
  }]));
  try {
    const reloaded = await import('../../app/ui/lib/ssh-connection-profiles.ts?legacy');
    assert.deepEqual(get(reloaded.sshProfiles), [{
      id: 'legacy', name: 'Archive', palette: 'copper', customAccent: '#e76300', target: { host: 'archive-lan' },
    }]);
  } finally {
    if (previous) stored.set('tagrex.sshProfiles', previous);
    else stored.delete('tagrex.sshProfiles');
  }
});
