import assert from 'node:assert/strict';
import { test } from 'node:test';
import { eqNoteHz, eqNoteReadout, eqPitch, snapEqNote } from '../../app/ui/js/audio-eq-notes.ts';

test('the musical ruler and readout use A4 = 440 Hz', () => {
  assert.equal(eqNoteHz(69), 440);
  assert.equal(eqPitch(880), 81);
  assert.equal(eqNoteReadout(440), 'A4');
  assert.equal(eqNoteReadout(442), 'A4 +8¢');
  assert.equal(eqNoteReadout(438), 'A4 −8¢');
});

test('note snapping advances from the stored integer frequency and respects band limits', () => {
  assert.equal(snapEqNote(441, 20, 20_000), 440);
  assert.equal(snapEqNote(441, 20, 20_000, -1), 440);
  assert.equal(snapEqNote(441, 20, 20_000, 1), 466);
  assert.equal(snapEqNote(466, 20, 20_000, -1), 440);
  assert.equal(snapEqNote(466, 20, 20_000, 1), 494);
  assert.equal(snapEqNote(441, 441, 465), undefined);
  assert.equal(snapEqNote(440, 440, 441, 1), undefined);
  assert.equal(snapEqNote(470, 440, 466), 466);
});
