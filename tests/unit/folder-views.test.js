import { test } from 'node:test';
import assert from 'node:assert/strict';
import { folderPathKey, isWithinFolder } from '../../app/ui/js/folder-views.js';

test('a Windows folder view handles either separator and keeps native canonical case', () => {
  assert.equal(folderPathKey('C:\\Music\\Album\\', true), 'C:/Music/Album');
  assert.notEqual(folderPathKey('C:/Music/Album', true), folderPathKey('C:/Music/album', true));
  assert.equal(isWithinFolder('C:\\Music\\Album\\Disc 2\\Track.flac', 'C:/Music/Album', true), true);
  assert.equal(isWithinFolder('C:/Music/album/Track.flac', 'C:/Music/Album', true), false);
});

test('a recursive folder view uses whole path components', () => {
  assert.equal(isWithinFolder('/music/Album/Disc 2/Track.flac', '/music/Album/', false), true);
  assert.equal(isWithinFolder('/music/Album II/Track.flac', '/music/Album', false), false);
  assert.equal(isWithinFolder('/music/Album\\Disc/Track.flac', '/music/Album', false), false);
});
