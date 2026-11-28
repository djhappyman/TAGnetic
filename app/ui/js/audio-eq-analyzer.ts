export const analyzerRanges = [48, 72, 96] as const;
export const analyzerTilts = [0, 3, 4.5, 6] as const;
export const analyzerReleaseLabels = { fast: 'Fast', balanced: 'Balanced', slow: 'Slow' } as const;

export type AnalyzerSettings = {
  range: typeof analyzerRanges[number];
  tilt: typeof analyzerTilts[number];
  release: keyof typeof analyzerReleaseLabels;
  autoGrab: boolean;
  fillBefore: boolean;
  fillAfter: boolean;
};

export const defaultAnalyzerSettings: Readonly<AnalyzerSettings> = {
  range: 96,
  tilt: 0,
  release: 'balanced',
  autoGrab: true,
  fillBefore: false,
  fillAfter: true,
};

const analyzerSettingsKey = 'tagnetic.eqAnalyzerSettings';

export function readAnalyzerSettings(): AnalyzerSettings {
  try {
    const saved: Partial<AnalyzerSettings> | null = JSON.parse(localStorage.getItem(analyzerSettingsKey) ?? 'null');
    const { range, tilt, release, autoGrab, fillBefore, fillAfter } = saved ?? {};
    return {
      range: range !== undefined && analyzerRanges.includes(range) ? range : defaultAnalyzerSettings.range,
      tilt: tilt !== undefined && analyzerTilts.includes(tilt) ? tilt : defaultAnalyzerSettings.tilt,
      release: release === 'fast' || release === 'slow' ? release : defaultAnalyzerSettings.release,
      autoGrab: typeof autoGrab === 'boolean' ? autoGrab : defaultAnalyzerSettings.autoGrab,
      fillBefore: typeof fillBefore === 'boolean' ? fillBefore : defaultAnalyzerSettings.fillBefore,
      fillAfter: typeof fillAfter === 'boolean' ? fillAfter : defaultAnalyzerSettings.fillAfter,
    };
  } catch {
    return { ...defaultAnalyzerSettings };
  }
}

export function saveAnalyzerSettings(settings: AnalyzerSettings) {
  try { localStorage.setItem(analyzerSettingsKey, JSON.stringify(settings)); }
  catch { /* Keep the current settings if local storage is unavailable. */ }
}
