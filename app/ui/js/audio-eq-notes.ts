const noteNames = ['C', 'C♯', 'D', 'D♯', 'E', 'F', 'F♯', 'G', 'G♯', 'A', 'A♯', 'B'];

export function eqPitch(hz: number): number {
  return 69 + 12 * Math.log2(hz / 440);
}

export function eqNoteHz(pitch: number): number {
  return 440 * 2 ** ((pitch - 69) / 12);
}

export function eqNoteName(pitch: number): string {
  return noteNames[(pitch % 12 + 12) % 12] + (Math.floor(pitch / 12) - 1);
}

export function eqNoteReadout(hz: number): string {
  const pitch = eqPitch(hz);
  const note = Math.round(pitch);
  const cents = Math.round((pitch - note) * 100);
  return eqNoteName(note) + (cents ? ` ${cents > 0 ? '+' : '−'}${Math.abs(cents)}¢` : '');
}

export function snapEqNote(hz: number, minimum: number, maximum: number, direction?: -1 | 1): number | undefined {
  if (maximum < minimum) return;
  // Recipes store whole Hz. Check the rounded frequency to keep a valid note at either boundary.
  const first = Math.ceil(eqPitch(Math.ceil(minimum) - 0.5));
  const last = Math.ceil(eqPitch(Math.floor(maximum) + 0.5)) - 1;
  if (last < first) return;
  let note = Math.min(last, Math.max(first, Math.round(eqPitch(hz))));
  if (direction) {
    for (; note >= first && note <= last; note += direction) {
      const frequency = Math.round(eqNoteHz(note));
      if (direction * (frequency - hz) > 0) return frequency;
    }
    return;
  }
  return Math.round(eqNoteHz(note));
}
