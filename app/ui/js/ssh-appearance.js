// Each preset defines the shell, work surface and accent for both modes.
export const SSH_PALETTES = {
  petrol: { label: 'Petrol', dark: ['#151e22', '#1d292d', '#7bc7c0'], light: ['#e4eded', '#f3f8f7', '#286b66'] },
  amethyst: { label: 'Amethyst', dark: ['#201c29', '#2a2535', '#bca5ed'], light: ['#ede8f4', '#f8f5fb', '#644b93'] },
  moss: { label: 'Moss', dark: ['#1b211b', '#242e23', '#a9ca91'], light: ['#e8eee2', '#f6f8f2', '#456639'] },
  copper: { label: 'Copper', dark: ['#211e1b', '#2a2521', '#dfa47d'], light: ['#f0e8e1', '#fbf6f0', '#8c5036'] },
  oxblood: { label: 'Oxblood', dark: ['#241d24', '#302630', '#d6a1b6'], light: ['#f1e7ec', '#fbf5f7', '#8d4662'] },
  steel: { label: 'Steel', dark: ['#171e27', '#1f2a37', '#93b9e7'], light: ['#e5edf6', '#f4f8fc', '#3c6090'] },
};

/** @typedef {keyof typeof SSH_PALETTES} SshPalette */
/** @typedef {{ palette: SshPalette, customAccent?: string }} SshAppearance */

function channels(hex) {
  return [1, 3, 5].map(index => Number.parseInt(hex.slice(index, index + 2), 16));
}

export function isSshPalette(value) {
  return Object.hasOwn(SSH_PALETTES, value);
}

/** @returns {SshPalette} */
export function legacySshPalette(colour) {
  if (!/^#[a-f0-9]{6}$/iu.test(colour)) return 'petrol';
  const original = channels(colour);
  const low = Math.min(...original);
  const range = Math.max(...original) - low;
  if (range < 12) return 'steel';
  const hue = original.map(value => (value - low) / range);
  const distance = ([,, accent]) => {
    const rgb = channels(accent);
    const min = Math.min(...rgb);
    const span = Math.max(...rgb) - min;
    return rgb.reduce((sum, value, index) => sum + ((value - min) / span - hue[index]) ** 2, 0);
  };
  return /** @type {SshPalette} */ (Object.keys(SSH_PALETTES)
    .sort((a, b) => distance(SSH_PALETTES[a].dark) - distance(SSH_PALETTES[b].dark))[0]);
}

function blend(base, ink, ratio) {
  const target = channels(ink);
  return '#' + channels(base).map((value, index) =>
    Math.round(value * (1 - ratio) + target[index] * ratio).toString(16).padStart(2, '0')
  ).join('');
}

/** @param {SshAppearance} appearance */
export function sshAccent(appearance, isDark) {
  return appearance.customAccent ?? SSH_PALETTES[appearance.palette][isDark ? 'dark' : 'light'][2];
}

/** @param {SshAppearance} appearance */
export function sshSurfaceRoles(appearance, isDark) {
  const [panel, bg] = SSH_PALETTES[appearance.palette][isDark ? 'dark' : 'light'];
  const text = isDark ? '#edf0f4' : '#20252c';
  const muted = isDark ? '#bcc5d0' : '#495562';
  return {
    '--panel': panel,
    '--bg': bg,
    '--panel-hover': blend(panel, text, .09),
    '--row-stripe': blend(bg, text, .026),
    '--row-hover': blend(bg, text, .09),
    '--border': blend(bg, text, .21),
    '--text': text,
    '--muted': muted,
    '--field-ghost': muted,
  };
}
