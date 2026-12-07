import { TEXT_FUNCTIONS, readFunction, argumentDisplay, buildFunction } from './mock-function-pattern.js';
import { mockNumberingEdits } from './mock-numbering.js';
import { mockMatches, mockSuggestions } from './query-mock.js';
// The browser-only fake of the Rust command layer (#143 split it out of app.js).
//
// Loaded in every build but reached only when `window.__TAURI__` is absent —
// that is, when the UI is served as plain files to develop or verify it without
// the native shell. It keeps its own in-memory library and answers every
// command the frontend sends, closely enough to drive the interface. It is NOT
// a second implementation of the backend: anything subtle has to be checked in
// the real app.
//
// It reaches for two things the real UI owns — a file-name helper and the
// vinyl-position parser — because it fakes what the backend derives from them.
import { fileName, plural } from "./dom.js";

// A plan the way the backend now shapes one (#268): the English it composed,
// plus the code and values the interface renders from. The mock stands in for
// the backend, so it has to hand over both or the browser path would exercise
// only the fallback.
let mockBpmCancel = false;
let artworkOptimiserEpoch = 0;
function mockImportedCoverChange(track, image, mode) {
  if (!image || mode === 'never') return null;
  const old = track.coverSet || (track.cover ? [mockCoverImage(track.cover, 'front')] : []);
  if (mode === 'if-missing' && old.length) return null;
  const next = [...old];
  const front = next.findIndex(cover => cover.kind === 'front');
  const incoming = { ...image, kind: 'front', description: image.description || '' };
  if (front < 0) next.unshift(incoming); else next[front] = incoming;
  return JSON.stringify(old) === JSON.stringify(next) ? null : { old, new: next };
}
function plan(description, message, changes, notes = []) {
  return { description, message: { args: {}, count: null, ...message }, notes, changes };
}
import { parseVinylPosition, sideLetterOf } from "./vinyl.js";

// A group as the sequence of scoped chains it runs as, mirroring the backend's
// `build_segments` (#250): a rule may name its own target, and consecutive rules
// that agree are one chain. Without this the mock would apply a mixed chain as
// though every rule shared the group's scope, and a browser check of per-rule
// scopes would pass while the real thing did something else.
function mockSegments(group) {
  const out = [];
  for (const rule of group.rules || []) {
    const scope = rule.scope || group.scope;
    const last = out[out.length - 1];
    if (last && last.scope === scope) last.rules.push(rule);
    else out.push({ scope, rules: [rule] });
  }
  return out;
}

// Browser-only fake of the native player: a wall-clock timer advances position,
// auto-advances to the queued `next` on end, and reports status — enough to
// exercise the polling/gapless-feed UI without the rodio backend. Uses a short
// fixed duration so transitions are quick to observe.
const mockPlayer = {
  current: null,
  next: null,
  duration: 600, // seconds (long, so tests aren't raced by natural track end)
  base: 0, // position at last (re)start
  started: 0, // Date.now() when the current run began
  pausedAt: 0, // Date.now() when paused, else 0
  position() {
    if (!this.current) return 0;
    const now = this.pausedAt || Date.now();
    return this.base + (now - this.started) / 1000;
  },
  restart(base = 0) {
    this.base = base;
    this.started = Date.now();
    this.pausedAt = 0;
  },
  status() {
    if (this.current) {
      // Advance across the (gapless) boundary when the current track ends.
      if (this.position() >= this.duration) {
        if (this.next) {
          this.current = this.next;
          this.next = null;
          this.restart(0);
        } else {
          this.current = null;
        }
      }
    }
    return {
      path: this.current,
      is_paused: !!this.pausedAt,
      position_secs: this.current ? Math.min(this.position(), this.duration) : 0,
      duration_secs: this.current ? this.duration : 0,
      // Mirrors the backend's PRIME_LEAD_SECS gate: the queue is primed near
      // the END of the track, not at its start, so a Repeat change mid-track
      // still decides what plays next.
      wants_next: !!this.current && !this.next && this.duration - this.position() <= 5,
    };
  },
};

// Compact Camelot/Open Key/musical converter — the browser-only mirror of the
// backend KeyNotation step, so the transform preview shows real conversions.
// A representative Cyrillic/Greek transliteration for the dev mock only (#72);
// the authoritative, complete table lives in Rust (transform.rs). Enough to see
// the pipeline work in the Browser pane ("Пётр" -> "Pyotr").
function mockTransliterate(value) {
  const MAP = {
    а: "a", б: "b", в: "v", г: "g", д: "d", е: "e", ё: "yo", ж: "zh", з: "z",
    и: "i", й: "y", к: "k", л: "l", м: "m", н: "n", о: "o", п: "p", р: "r",
    с: "s", т: "t", у: "u", ф: "f", х: "kh", ц: "ts", ч: "ch", ш: "sh",
    щ: "shch", ъ: "", ы: "y", ь: "", э: "e", ю: "yu", я: "ya",
    α: "a", β: "v", γ: "g", δ: "d", ε: "e", θ: "th", λ: "l", ς: "s", σ: "s", ω: "o",
  };
  return [...String(value)]
    .map((ch) => {
      const lower = ch.toLowerCase();
      const mapped = MAP[lower];
      if (mapped == null) return ch;
      return ch === lower || mapped === "" ? mapped : mapped[0].toUpperCase() + mapped.slice(1);
    })
    .join("");
}

// The reverse direction for the dev mock only (#137) — the authoritative table
// and the per-word guard live in Rust (transform.rs). Same shape: longest run
// first, and a word holding a letter with no Cyrillic reading is left alone.
function mockUntransliterate(value) {
  const RUNS = [
    ["shch", "щ"], ["yo", "ё"], ["yu", "ю"], ["ya", "я"], ["zh", "ж"], ["kh", "х"],
    ["ts", "ц"], ["ch", "ч"], ["sh", "ш"], ["a", "а"], ["b", "б"], ["v", "в"],
    ["g", "г"], ["d", "д"], ["e", "е"], ["z", "з"], ["i", "и"], ["y", "й"],
    ["k", "к"], ["l", "л"], ["m", "м"], ["n", "н"], ["o", "о"], ["p", "п"],
    ["r", "р"], ["s", "с"], ["t", "т"], ["u", "у"], ["f", "ф"],
  ];
  return String(value).replace(/[\p{L}\p{N}']+/gu, (word) => {
    const lower = word.toLowerCase();
    let out = "";
    for (let at = 0; at < word.length; ) {
      if (!/[a-z]/.test(lower[at])) {
        out += word[at++];
        continue;
      }
      const run = RUNS.find(([latin]) => lower.startsWith(latin, at));
      if (!run) return word; // no Cyrillic reading — keep the word whole
      out += word[at] === lower[at] ? run[1] : run[1].toUpperCase();
      at += run[0].length;
    }
    return out;
  });
}

// The string a FROM NAME mask is matched against (#139), for the dev mock: the
// stem plus one parent folder per separator in the pattern.
// A stand-in image for the dev mock: a flat SVG square of the given colour.
function mockCoverImage(fill, kind) {
  return {
    mime: "image/svg+xml",
    data_base64: btoa(
      `<svg xmlns='http://www.w3.org/2000/svg' width='40' height='40'><rect width='40' height='40' fill='${fill}'/></svg>`,
    ),
    kind,
    description: "",
  };
}

function mockNameSubject(path, mask) {
  const depth = (mask.match(/[/\\]/g) || []).length;
  const parts = path.split("/");
  const stem = (parts.pop() || "").replace(/\.[^.]*$/, "");
  return [...parts.slice(Math.max(0, parts.length - depth)), stem].join("/");
}

// Mask -> tags for the dev mock only. Plain placeholders, stated widths (#140)
// and %skip%, no conditional sections: enough to drive the panel in a browser.
// The real bidirectional grammar is mask.rs, and this is not a second
// implementation of it — anything subtle must be checked in the native app.
const MOCK_INTEGER_FIELDS = ["track", "tracktotal", "disc", "disctotal"];
// A track number the backend accepts: digits, or a vinyl position (#641).
const mockTrackNumberOk = (value) => /^(?:\d+|[A-Za-z]{1,2}\d{0,3}|\d{1,3}[A-Za-z])$/.test(value);
// The first of the lines with the commonest tab count — the backend's
// `typical_text_list_line` (#521).
function mockTypicalLine(lines) {
  const tabs = (line) => line.split("\t").length - 1;
  const counts = new Map();
  for (const line of lines) counts.set(tabs(line), (counts.get(tabs(line)) || 0) + 1);
  let best = null;
  for (const [count, n] of counts) {
    if (best === null || n > counts.get(best) || (n === counts.get(best) && count > best)) best = count;
  }
  return lines.find((line) => tabs(line) === best) || "";
}

function mockExtractFromName(mask, subject) {
  const fields = [];
  let pattern = "^";
  for (const part of mask.replace(/\\/g, "/").split(/(%[a-z]+(?::\d+)?%)/i)) {
    if (!part) continue;
    const placeholder = /^%([a-z]+)(?::(\d+))?%$/i.exec(part);
    if (!placeholder) {
      pattern += part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
      continue;
    }
    const field = placeholder[1].toLowerCase();
    const width = placeholder[2] ? +placeholder[2] : 0;
    if (field === "skip") {
      pattern += "(?:.+?)";
      continue;
    }
    fields.push(field);
    // A stated width is a fixed length, digits on the integer fields.
    pattern += width
      ? `(${MOCK_INTEGER_FIELDS.includes(field) ? "\\d" : "."}{${width}})`
      : "(.+?)";
  }
  const match = new RegExp(pattern + "$").exec(subject);
  if (!match) return null;
  // The integer fields are stored as numbers, so the backend writes a name's
  // "05" as "5"; normalize here too or the mock shows a value the app wouldn't.
  const numeric = ["track", "tracktotal", "disc", "disctotal"];
  return fields.map((field, i) => {
    // Raw, trimmed and normalized — cleaning up is a chain over the staged plan
    // now (#159), not something extraction does.
    const value = match[i + 1].trim();
    return [field, numeric.includes(field) && /^\d+$/.test(value) ? String(+value) : value];
  });
}

// One chain over one value, for the dev mock only — shared by the single-chain
// preview and the checklist run so the two can't drift apart.
function mockApplyRules(value, rules) {
  let out = value;
  for (const rule of rules || []) {
    if (rule.enabled === false) continue; // disabled step (#57)
    if (rule.kind === "replace" && rule.from) {
      if (rule.regex) {
        out = out.replace(new RegExp(rule.from, rule.case_sensitive ? "g" : "gi"), rule.to);
      } else {
        const escaped = rule.from.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
        const flags = rule.case_sensitive ? "gu" : "giu";
        if (rule.whole_word) {
          const pattern = "(^|[^\\p{L}\\p{N}_])(" + escaped + ")(?=$|[^\\p{L}\\p{N}_])";
          out = out.replace(new RegExp(pattern, flags), (_, prefix) => prefix + rule.to);
        } else out = out.replace(new RegExp(escaped, flags), () => rule.to);
      }
    } else if (rule.kind === "case" && rule.style === "title") {
      const small = new Set(rule.small_words || []);
      const words = [...out.matchAll(/[\p{L}\p{N}']+/gu)];
      out = out.replace(/[\p{L}\p{N}']+/gu, (w, at) => {
        const inner = at !== words[0].index && at !== words[words.length - 1].index;
        return inner && small.has(w.toLowerCase()) ? w.toLowerCase() : w[0].toUpperCase() + w.slice(1).toLowerCase();
      });
    } else if (rule.kind === "case" && rule.style === "lower") {
      out = out.toLowerCase();
    } else if (rule.kind === "case" && rule.style === "upper") {
      out = out.toUpperCase();
    } else if (rule.kind === "key") {
      out = mockKeyNotation(out, rule.style);
    } else if (rule.kind === "transliterate") {
      out = mockTransliterate(out);
    } else if (rule.kind === "untransliterate") {
      out = mockUntransliterate(out);
    }
  }
  return out;
}

function mockKeyNotation(value, style) {
  const MAJOR = [8, 3, 10, 5, 12, 7, 2, 9, 4, 11, 6, 1];
  const MINOR = [5, 12, 7, 2, 9, 4, 11, 6, 1, 8, 3, 10];
  const NAMES = ["C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];
  const s = String(value).trim();
  if (!s) return value;
  let pitch, minor;
  if (/^\d/.test(s)) {
    const m = s.match(/^(\d{1,2})\s*([ABmd])$/i);
    if (!m) return value;
    const num = +m[1];
    if (num < 1 || num > 12) return value;
    const letter = m[2].toUpperCase();
    minor = letter === "A" || letter === "M";
    const table = minor ? MINOR : MAJOR;
    const camelot = letter === "A" || letter === "B" ? num : ((num + 6) % 12) + 1;
    pitch = table.indexOf(camelot);
    if (pitch < 0) return value;
  } else {
    const m = s.match(/^([A-Ga-g])([#♯sb♭]?)\s*(.*)$/);
    if (!m) return value;
    const base = { C: 0, D: 2, E: 4, F: 5, G: 7, A: 9, B: 11 }[m[1].toUpperCase()];
    let p = base + (/[#♯s]/.test(m[2]) ? 1 : /[b♭]/.test(m[2]) ? -1 : 0);
    pitch = ((p % 12) + 12) % 12;
    const mode = m[3].replace(/[\s-]/g, "").toLowerCase();
    if (mode === "" || mode.startsWith("maj")) minor = false;
    else if (mode === "m" || mode.startsWith("min")) minor = true;
    else return value;
  }
  if (style === "musical") return NAMES[pitch] + (minor ? "m" : "");
  const table = minor ? MINOR : MAJOR;
  if (style === "openkey") return (((table[pitch] + 4) % 12) + 1) + (minor ? "m" : "d");
  return table[pitch] + (minor ? "A" : "B"); // camelot
}

// ---- browser-only mock (no effect inside Tauri) ----
// Locked fields (#48), held for the page's life the way the session holds them.
let mockLockedFields = new Set();

function renderMockColumn(args, tracks) {
  // The real backend parses the mask first, so an unknown placeholder is an
  // error before any file is touched — the editor relies on that to reject a
  // typo once instead of blanking the column on every repaint. Model it, or
  // the dev path silently accepts patterns the app would refuse.
  const known = [
    "artist", "title", "album", "albumartist", "track", "tracktotal", "disc",
    "disctotal", "year", "genre", "comment", "composer", "publisher", "bpm",
    "isrc", "key", "catalognumber", "url", "media", "side", "skip",
    "filename", "fileext", "filenameext", "filepath", "foldername",
    "foldername2", "foldername3", "_length", "_length_sec", "_bitrate",
    "_samplerate", "_channels", "_codec", "_filesize", "_filesize_bytes",
    "_filedate",
  ];
  for (const [, name] of String(args.pattern || "").matchAll(/%([a-z_0-9]+?)(?::\d+)?%/gi)) {
    if (!known.includes(name.toLowerCase())) {
      return Promise.reject(`unknown placeholder: ${name}`);
    }
  }
  return Promise.resolve(
    (args.paths || []).map((path) => {
      const t = (tracks || []).find((x) => x.path === path);
      return String(args.pattern || "").replace(/%([a-z_]+)(?::(\d+))?%/gi, (_, name, width) => {
        const key = name.toLowerCase();
        if (key === "filename") return fileName(path).replace(/\.[^.]*$/, "");
        if (key === "_codec") return "MP3";
        if (key === "side") return sideLetterOf(t?.tags.media, t?.tags.disc) || "";
        const value = (t && t.tags && t.tags[key]) || "";
        return width && /^\d+$/.test(value) ? String(value).padStart(Number(width), "0") : value;
      });
    })
  );

}

function mockInvoke(cmd, args) {
  mockInvoke.state = mockInvoke.state || {
    tracks: [
      // The second file deliberately carries a stale ID3v1 block as well (#47),
      // so the Tag types column and the editor's line have something to show.
      // The first carries a `cover` so the editor's cover well and the player's
      // now-playing thumbnail (#275) both have embedded art to show in browser-dev.
      { path: "/music/01 - the x factor - desert rain.mp3", format: "Mp3", compilation_field: "custom:TCMP", duration_secs: 278, cover: "#2f6f4f", has_cover: true, tag_blocks: [{ label: "ID3v2", kind: "id3v2", read_from: true }], tags: { artist: "The X Factor", title: "Desert Rain", album: "La Bush", year: "1996" } },
      { path: "/music/02 - wish mountain - radio.mp3", format: "Mp3", compilation_field: "custom:TCMP", duration_secs: 142, has_cover: false, tag_blocks: [{ label: "ID3v2", kind: "id3v2", read_from: true }, { label: "ID3v1", kind: "id3v1", read_from: false }], tags: { artist: "Wish Mountain", title: "Radio", album: "La Bush", year: "1996" } },
      { path: "/music/03 - u-hi - feel it.mp3", format: "Mp3", compilation_field: "custom:TCMP", duration_secs: 605, tag_blocks: [{ label: "ID3v2", kind: "id3v2", read_from: true }, { label: "APE", kind: "ape", read_from: false }], tags: { artist: "U-Hi?", title: "Feel It", album: "La Bush", year: "1996", bpm: "128", isrc: "BEA509600123" } },
    ],
    history: [],
  };
  const s = mockInvoke.state;
  const findTrack = (p) => s.tracks.find((x) => x.path === p);
  // The first required placeholder (outside [...]) a track leaves empty, the
  // way the backend reports it (#411); null when the mask can render.
  const missingRequired = (mask, t) => {
    const outside = mask.replace(/\[[^\]]*\]/g, "");
    for (const m of outside.matchAll(/%([a-z]+)(?::\d+)?%/g)) {
      if (!(t.tags[m[1]] || "").trim()) return m[1];
    }
    return null;
  };
  const tallyMissing = (mask, paths) => {
    const out = [];
    for (const p of paths) {
      const t = findTrack(p);
      const field = t && missingRequired(mask, t);
      if (!field) continue;
      const entry = out.find((u) => u.field === field);
      if (entry) {
        entry.files += 1;
        entry.paths.push(p);
      } else out.push({ field, files: 1, paths: [p] });
    }
    return out;
  };
  // What the backend's parser refuses, in the shape it refuses with (#540): an
  // unknown placeholder or an unclosed call, enough to exercise the mask
  // builder's error line in a browser.
  const maskError = (mask) => {
    const known = /^(artist|albumartist|title|album|year|track|tracktotal|disc|disctotal|genre|bpm|key|comment|composer|label|catalognumber|filename|fileext|foldername|side)$/i;
    for (const [, name] of String(mask).matchAll(/%([a-z_0-9]+?)(?::\d+)?%/gi)) {
      if (!known.test(name)) {
        return { message: { code: "error.mask.unknownPlaceholder", args: { name }, count: null }, text: `Unknown placeholder: %${name}%` };
      }
    }
    const call = /\$([a-z]+)\(/i.exec(mask);
    if (call && (mask.match(/\(/g) || []).length > (mask.match(/\)/g) || []).length) {
      return { message: { code: "error.mask.unclosedCall", args: { name: call[1] }, count: null }, text: `Unclosed function call: $${call[1]}( is missing its )` };
    }
    return null;
  };
  // Whether a target's folder is new (#385): the mock's "disk" is its track
  // list, so a folder exists when some track already lives in it.
  const createsFolder = (target) => {
    const dir = target.slice(0, target.lastIndexOf("/"));
    return !s.tracks.some((x) => x.path.startsWith(dir + "/"));
  };
  switch (cmd) {
    case 'library_query': {
      const {request}=args;const indices=mockMatches(s.tracks,request.query);
      let groups=[],duplicateStatus='not_scanned',matched=indices;
      if(request.query.mode==='duplicates') {
        const scan=s.queryDuplicateScan;
        if(scan&&scan.kind===request.query.duplicateKind){
          duplicateStatus=scan.status;const allowed=new Set(indices);
          groups=scan.groups.filter(g=>g.indices.some(i=>allowed.has(i)));
          matched=[...new Set(groups.flatMap(g=>g.indices))];
        }else matched=[];
      }
      return Promise.resolve({requestId:request.requestId,snapshotId:1,total:s.tracks.length,matched:matched.length,indices:matched,paths:s.tracks.map(t=>t.path),elapsedMs:0,cancelled:false,duplicateStatus,groups,groupsRevision:s.queryDuplicateScan?.groupsRevision||0,groupsCount:s.queryDuplicateScan?.groups?.length||0,skipped:0,errors:0});
    }
    case 'library_suggest': {
      const scan=s.queryDuplicateScan,dup=args.request.query.mode==='duplicates';
      const members=dup?['running','complete'].includes(scan?.status)&&scan.kind===args.request.query.duplicateKind?[...new Set(scan.groups.flatMap(g=>g.indices))].map(i=>s.tracks[i]):[]:s.tracks;
      return Promise.resolve({requestId:args.request.requestId,snapshotId:1,suggestions:mockSuggestions(members,args.request),truncated:false});
    }
    case 'library_duplicates_start': {
      const byKey=new Map();
      s.tracks.forEach((track,i)=>{
        const key=args.kind==='exact'?track.mockHash:args.kind==='same_audio'?track.mockAudioId:track.mockFingerprint;
        if(!key)return;if(!byKey.has(key))byKey.set(key,[]);byKey.get(key).push(i);
      });
      const groups=[...byKey.values()].filter(indices=>indices.length>1).map((indices,i)=>({id:`duplicate-${i}`,label:s.tracks[indices[0]].tags.title||'Duplicate group',reason:'Browser fixture evidence',confidence:args.kind==='exact'?'exact':args.kind==='same_audio'?'audio':'likely',indices}));
      s.queryDuplicateScan={kind:args.kind,groups,groupsCount:groups.length,groupsRevision:1,phase:'complete',jobId:1,snapshotId:1,status:'complete',processed:s.tracks.length,total:s.tracks.length,skipped:0,errors:0};
      return Promise.resolve(s.queryDuplicateScan);
    }
    case 'library_duplicates_status':return Promise.resolve(s.queryDuplicateScan||{status:'cancelled',groups:[]});
    case 'library_duplicates_cancel':s.queryDuplicateScan={...s.queryDuplicateScan,status:'cancelled',phase:'cancelled',groups:[],groupsCount:0,groupsRevision:(s.queryDuplicateScan?.groupsRevision||0)+1};return Promise.resolve(s.queryDuplicateScan);

    // Field locks (#48). The enforcement lives in the backend's plan gate and
    // has no browser stand-in, so locking here drives the UI — padlocks, inert
    // cells, disabled inputs — and nothing else.
    // Moving files to the Trash (#213). The browser has no trash and no files,
    // so the mock answers with what it was asked to remove — enough to drive
    // the confirmation, the rows leaving and the toast.
    case "trash_files":
      return Promise.resolve([...(args.paths || [])]);
    case "set_locked_fields":
      mockLockedFields = new Set(args.fields || []);
      return Promise.resolve();
    case "locked_fields":
      return Promise.resolve([...mockLockedFields]);
    case "open_library":
      // The backend refuses a path that is not a folder (#179); the mock has no
      // disk, so it refuses the shapes that can't be one — which is enough to
      // exercise the error path in a browser.
      // `does-not-exist` anywhere in the path is the mock's way to reach the
      // failure branch from a browser — there is no disk here to be missing.
      if (
        !args.root ||
        args.root !== args.root.trim() ||
        /^['"]|['"]$/.test(args.root) ||
        args.root.includes("does-not-exist")
      ) {
        // The shape the backend rejects with (#268): a code and its values,
        // plus the English it composed for itself.
        return Promise.reject({
          message: { code: "error.missingLibrary", args: { path: args.root }, count: null },
          text: `no such folder: ${args.root}`,
        });
      }
      s.folderTabRoot = args.root;
      return Promise.resolve();
    case "add_library_folder": {
      const base = s.folderTabRoot?.replace(/\/+$/, '');
      const folder = args.folder?.replace(/\/+$/, '');
      if (base && folder && (base === folder || folder.startsWith(base + '/'))) {
        return Promise.resolve(folder);
      }
      return Promise.reject('Choose a folder inside the current library');
    }
    case "artwork_import_sources": {
      const result = { assignments: [], missing: [], skipped_existing: [] };
      const paths = [];
      for (const path of args.paths || []) {
        const track = s.tracks.find(track => track.path === path);
        if (!args.replaceExisting && track?.has_cover) result.skipped_existing.push(path);
        else if (!args.firstImage && (!args.pattern || args.pattern.includes('missing'))) result.missing.push(path);
        else paths.push(path);
      }
      if (paths.length) result.assignments.push({ paths, cover: {mime:'image/png', data_base64:'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGMQ7i39DwAD4QIVpEsIfQAAAABJRU5ErkJggg=='} });
      return Promise.resolve(result);
    }
    case "read_cover_image":
      // Browser-dev stand-in: echo a tiny 1x1 PNG as the "read" cover so the
      // embed flow can be exercised without touching disk (#133).
      return Promise.resolve({
        mime: "image/png",
        data_base64:
          "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGMQ7i39DwAD4QIVpEsIfQAAAABJRU5ErkJggg==",
      });
    // Nothing hands paths to a browser tab (#51).
    case "take_launch_paths":
      return Promise.resolve([]);
    case "open_drop": {
      // Mirror the backend resolver enough to exercise both modes + grouping:
      // a path with no file extension is treated as a folder, everything else a
      // loose file. One folder alone → library; anything else → file-set.
      const paths = args.paths || [];
      const isFolder = (p) => !/\.[a-z0-9]+$/i.test(p.replace(/[\\/]+$/, ""));
      const dirs = paths.filter(isFolder).map((d) => "/dropped/" + d.replace(/[\\/]+$/, ""));
      const files = paths.filter((p) => !isFolder(p));
      const mk = (path, artist, title) => ({
        path,
        format: "Mp3",
        compilation_field: "custom:TCMP",
        tags: { artist, title, album: "Dropped", year: "2020" },
      });
      if (dirs.length === 1 && files.length === 0) {
        const root = dirs[0];
        // Nested subfolders + a loose root file, to exercise the folder-path
        // group labels (#129).
        s.tracks = [
          mk(`${root}/CD1/01 a.mp3`, "Library", "A"),
          mk(`${root}/CD1/02 b.mp3`, "Library", "B"),
          mk(`${root}/CD2/01 c.mp3`, "Library", "C"),
          mk(`${root}/00 root note.mp3`, "Library", "Root file"),
        ];
        s.folderTabRoot = root;
        return Promise.resolve({ mode: "library", root, folders: [] });
      }
      const all = [];
      dirs.forEach((base, di) => {
        all.push(mk(`${base}/01 track.mp3`, `Folder ${di + 1}`, "Track 1"));
        all.push(mk(`${base}/02 track.mp3`, `Folder ${di + 1}`, "Track 2"));
      });
      // Reopening current paths during a folder addition retains their metadata,
      // as the real backend's filesystem reader does.
      const existing = new Map(s.tracks.map(track => [track.path, track]));
      files.forEach((f) => all.push(existing.get(f) || mk(`/dropped/${f}`, "Loose", f)));
      s.tracks = [...new Map(all.map(track => [track.path, track])).values()];
      s.folderTabRoot = null;
      return Promise.resolve({ mode: "files", root: "/dropped", folders: dirs });
    }
    case "open_mask_guide":
      return Promise.resolve();
    // The core's SMALL_WORDS (#537), copied for the dev mock only.
    case "small_word_lists":
      return Promise.resolve([["en", ["a", "an", "the", "and", "but", "or", "nor", "for", "so", "yet", "as", "at", "by", "in", "of", "off", "on", "per", "to", "up", "via", "from", "into", "onto", "with"]], ["de", ["der", "die", "das", "den", "dem", "des", "ein", "eine", "einen", "einem", "einer", "eines", "und", "oder", "aber", "im", "in", "am", "an", "auf", "aus", "bei", "mit", "nach", "von", "vom", "zu", "zum", "zur", "für"]], ["es", ["el", "la", "los", "las", "un", "una", "unos", "unas", "y", "e", "o", "u", "de", "del", "a", "al", "en", "con", "por", "para", "sin"]], ["fr", ["le", "la", "les", "un", "une", "des", "du", "de", "et", "ou", "à", "au", "aux", "en", "dans", "par", "pour", "sur", "avec", "sans"]], ["it", ["il", "lo", "la", "i", "gli", "le", "un", "uno", "una", "e", "ed", "o", "di", "del", "dello", "della", "dei", "degli", "delle", "da", "dal", "a", "al", "allo", "alla", "in", "nel", "nella", "con", "su", "per", "tra", "fra"]]]);
    case "open_release_page":
      // No system browser in the dev mock; just echo so the click is testable.
      console.log(`[mock] open_release_page ${args.source} ${args.id}`);
      return Promise.resolve();
    case "save_release_images": {
      // Mirror the backend naming + conflict flow so the confirm dialog can be
      // exercised: names are positional, and a previously-saved name conflicts
      // until overwrite is confirmed.
      const names = args.urls.map((_, i) =>
        i === 0 ? "folder.jpg" : i === 1 ? "cover.jpg" : `cover-${i - 1}.jpg`,
      );
      s.savedImages = s.savedImages || new Set();
      const conflicts = args.overwrite ? [] : names.filter((n) => s.savedImages.has(n));
      if (conflicts.length) return Promise.resolve({ written: [], conflicts });
      names.forEach((n) => s.savedImages.add(n));
      return Promise.resolve({ written: names.map((n) => `/music/${n}`), conflicts: [] });
    }
    case "read_track": {
      const track = findTrack(args.path);
      return track ? Promise.resolve(structuredClone(track)) : Promise.reject("File not in the open library");
    }
    case "read_track_rows": {
      const indexed = new Map(s.tracks.map(track => [track.path, track]));
      const selected = args.paths.map(path => indexed.get(path));
      return selected.every(Boolean)
        ? Promise.resolve(structuredClone(selected))
        : Promise.reject("File not in the open library");
    }
    case "list_tracks":
      return Promise.resolve(s.tracks);
    case "preview_rename": {
      if (maskError(args.mask)) return Promise.reject(maskError(args.mask));
      // #382: a separator in the mask restructures folders too, same as
      // preview_move below — anchored at the file's own current folder
      // (`dir`) rather than a shared destination, so renaming in place still
      // renames in place when the mask has none.
      const changes = args.paths
        .map((p) => {
          const t = findTrack(p);
          if (!t || missingRequired(args.mask, t)) return null;
          const dir = p.slice(0, p.lastIndexOf("/")).replace(/\/$/, "");
          const ext = p.slice(p.lastIndexOf("."));
          const rendered = args.mask
            .replace("%albumartist%", t.tags.albumartist || t.tags.artist || "")
            .replace("%artist%", t.tags.artist || "")
            .replace("%title%", t.tags.title || "")
            .replace("%album%", t.tags.album || "")
            .replace("%year%", t.tags.year || "")
            .replace("%track%", t.tags.track || "")
            .replace("%genre%", t.tags.genre || "");
          if (rendered.split(/[/\\]/).some((part) => !part.trim() || part === "..")) return null;
          const rename_to = `${dir}/${rendered}${ext}`;
          return rename_to === p
            ? null
            : { path: p, rename_to, rename_root: dir, creates_folder: createsFolder(rename_to), tag_changes: [] };
        })
        .filter(Boolean);
      return Promise.resolve({
        ...plan(`Rename by mask: ${args.mask}`, { code: "plan.renameByMask", args: { mask: args.mask } }, changes),
        unrendered: tallyMissing(args.mask, args.paths),
      });
    }
    case "probe_tags_from_name": {
      const subject = mockNameSubject(args.path, args.mask);
      const fields = mockExtractFromName(args.mask, subject);
      return Promise.resolve({ subject, fields: fields || [], matched: !!fields });
    }
    // The mask builder's FROM NAME list (#548): every name at once, the mask's
    // tags as columns, and a track number that is not a number marked unwritable.
    // The mask builder's FROM TEXT list (#550): every non-blank line, the nth
    // line the mask fits on the nth path, and the paths left over.
    case "probe_text_lines": {
      const mask = args.mask.replace(/\\t/g, "\t");
      const columns = [];
      for (const [, name] of String(mask).matchAll(/%([a-z_0-9]+?)(?::\d+)?%/gi)) {
        const key = name.toLowerCase();
        if (key !== "skip" && !columns.includes(key)) columns.push(key);
      }
      let next = 0;
      const lines = args.text
        .split(/\r?\n/)
        .map((line) => line.trim())
        .filter((line) => line !== "")
        .map((line) => {
          const fields = mockExtractFromName(mask, line);
          if (!fields) return { line, matched: false, fields: [], invalid: [], path: null };
          const invalid = fields.filter(([f, v]) => f === "track" && !mockTrackNumberOk(v)).map(([f]) => f);
          return { line, matched: true, fields, invalid, path: args.paths[next++] ?? null };
        });
      return Promise.resolve({ fields: columns, lines, spare_files: Math.max(0, args.paths.length - next) });
    }
    case "probe_tags_from_names": {
      const columns = [];
      for (const [, name] of String(args.mask).matchAll(/%([a-z_0-9]+?)(?::\d+)?%/gi)) {
        const key = name.toLowerCase();
        if (key !== "skip" && !columns.includes(key)) columns.push(key);
      }
      const files = args.paths.map((path) => {
        const subject = mockNameSubject(path, args.mask);
        const fields = mockExtractFromName(args.mask, subject);
        const invalid = (fields || []).filter(([f, v]) => f === "track" && !mockTrackNumberOk(v)).map(([f]) => f);
        return { subject, fields: fields || [], matched: !!fields, invalid };
      });
      return Promise.resolve({ fields: columns, files });
    }
    // FROM TEXT (#61): the lines the mask fits are the tracks, and the nth
    // track goes to the nth path — the backend's pairing.
    case "probe_tags_from_text": {
      const lines = args.text
        .split(/\r?\n/)
        .map((line) => line.trim())
        .filter((line) => line !== "");
      const mask = args.mask.replace(/\\t/g, "\t");
      const tracks = lines.map((line) => [line, mockExtractFromName(mask, line)]).filter(([, f]) => f);
      const first = tracks.length
        ? { subject: tracks[0][0], fields: tracks[0][1], matched: true }
        : { subject: mockTypicalLine(lines), fields: [], matched: false };
      return Promise.resolve({ first, tracks: tracks.length, skipped: lines.length - tracks.length });
    }
    case "preview_tags_from_text": {
      const tracks = args.text
        .split(/\r?\n/)
        .map((line) => line.trim())
        .filter((line) => line !== "")
        .map((line) => mockExtractFromName(args.mask.replace(/\\t/g, "\t"), line))
        .filter(Boolean);
      const changes = args.paths
        .map((p, i) => {
          const t = findTrack(p);
          if (!t || i >= tracks.length) return null;
          const tag_changes = tracks[i]
            .filter(([field, value]) => value && (t.tags[field] || "") !== value)
            .map(([field, value]) => ({ field, old: t.tags[field] || null, new: value, invalid: false }));
          return tag_changes.length ? { path: p, rename_to: null, tag_changes } : null;
        })
        .filter(Boolean);
      return Promise.resolve(
        plan(`Tags from text: ${args.mask}`, { code: "plan.tagsFromText", args: { mask: args.mask } }, changes)
      );
    }
    // #522: the browser has no backend to read the list's shape; a fixed
    // suggestion keeps the button's path exercisable.
    case "suggest_text_list_mask":
      return Promise.resolve(args.text.includes("\t") ? "%track%\\t%artist%\u2013\\t%title%[\\t%skip%]" : "%track%. %artist% - %title%");
    case "read_text_list":
      return Promise.resolve("01. Mock Artist - Mock Title\n02. Mock Artist - Second Title\n");
    case "preview_tags_from_name": {
      const changes = args.paths
        .map((p) => {
          const t = findTrack(p);
          if (!t) return null;
          const fields = mockExtractFromName(args.mask, mockNameSubject(p, args.mask));
          if (!fields) return null;
          const tag_changes = fields
            .filter(([field, value]) => value && (t.tags[field] || "") !== value)
            .map(([field, value]) => ({
              field,
              old: t.tags[field] || null,
              new: value,
              invalid: false,
            }));
          return tag_changes.length ? { path: p, rename_to: null, tag_changes } : null;
        })
        .filter(Boolean);
      return Promise.resolve(
        plan(`Tags from name: ${args.mask}`, { code: "plan.tagsFromName", args: { mask: args.mask } }, changes)
      );
    }
    case "preview_transform": {
      // Mirrors the backend closely enough to exercise the dialog: literal
      // replace plus title-casing, over tags or the file name.
      const applyRules = (value) => mockApplyRules(value, args.rules);
      const changes = args.paths
        .map((p) => {
          const t = findTrack(p);
          if (!t) return null;
          if (args.scope === "filename") {
            const dir = p.slice(0, p.lastIndexOf("/") + 1);
            const base = p.slice(p.lastIndexOf("/") + 1, p.lastIndexOf("."));
            const ext = p.slice(p.lastIndexOf("."));
            const renamed = applyRules(base);
            return renamed === base ? null : { path: p, rename_to: `${dir}${renamed}${ext}`, tag_changes: [] };
          }
          if (args.scope === "fileext") {
            const stem = p.slice(0, p.lastIndexOf("."));
            const ext = p.slice(p.lastIndexOf(".") + 1);
            const renamed = applyRules(ext);
            if (renamed === ext || !renamed.trim() || /[/\\.]/.test(renamed)) return null;
            return { path: p, rename_to: `${stem}.${renamed}`, tag_changes: [] };
          }
          const tag_changes = [];
          for (const [field, value] of Object.entries(t.tags)) {
            if (args.scope !== "tags" && args.scope !== field) continue;
            const next = applyRules(value);
            if (next !== value) tag_changes.push({ field, old: value, new: next });
          }
          return tag_changes.length ? { path: p, rename_to: null, tag_changes } : null;
        })
        .filter(Boolean);
      return Promise.resolve({ description: "Transform", changes });
    }
    // The checklist run (#137): groups in order, each seeing the last one's
    // result, ending in one change per file — same shape as the backend.
    case "preview_transform_groups": {
      const changes = args.paths
        .map((p) => {
          const t = findTrack(p);
          if (!t) return null;
          const dir = p.slice(0, p.lastIndexOf("/") + 1);
          let name = p.slice(p.lastIndexOf("/") + 1, p.lastIndexOf("."));
          let ext = p.slice(p.lastIndexOf(".") + 1);
          const tags = { ...t.tags };
          for (const group of args.groups) {
            for (const seg of mockSegments(group)) {
              if (seg.scope === "filename") {
                const next = mockApplyRules(name, seg.rules);
                if (next.trim()) name = next;
              } else if (seg.scope === "fileext") {
                const next = mockApplyRules(ext, seg.rules);
                if (next.trim() && !/[/\\.]/.test(next)) ext = next;
              } else {
                for (const [field, value] of Object.entries(tags)) {
                  if (seg.scope !== "tags" && seg.scope !== field) continue;
                  tags[field] = mockApplyRules(value, seg.rules);
                }
              }
            }
          }
          const tag_changes = Object.entries(tags)
            .filter(([field, value]) => value !== t.tags[field])
            .map(([field, value]) => ({ field, old: t.tags[field], new: value }));
          const file_name = `${name}.${ext}`;
          const renamed = file_name !== p.slice(p.lastIndexOf("/") + 1);
          if (!tag_changes.length && !renamed) return null;
          return { path: p, rename_to: renamed ? `${dir}${file_name}` : null, tag_changes };
        })
        .filter(Boolean);
      return Promise.resolve({ description: "Transform", changes });
    }
    // The same chains, over a STAGED plan rather than over the files (#142):
    // the input is what the plan proposes, and the output replaces it.
    case "preview_transform_over_plan": {
      const changes = args.plan.changes
        .map((c) => {
          const proposed = c.rename_to || c.path;
          // The folder the plan proposes, not the source's (#383) — as the
          // backend does, so a browser check can't pass on the old bug.
          const dir = proposed.slice(0, proposed.lastIndexOf("/") + 1);
          // The folders the mask made under its root are cleaned with the name
          // (#384); the root and everything above it are left alone.
          const root = c.rename_root ? c.rename_root.replace(/\/$/, "") : null;
          const below = root && dir.startsWith(root + "/") ? dir.slice(root.length + 1, -1) : "";
          let folders = below ? below.split("/") : [];
          let name = proposed.slice(proposed.lastIndexOf("/") + 1, proposed.lastIndexOf("."));
          let ext = proposed.slice(proposed.lastIndexOf(".") + 1);
          let tag_changes = (c.tag_changes || []).map((t) => ({ ...t }));
          for (const group of args.groups) {
            for (const seg of mockSegments(group)) {
              if (seg.scope === "filename") {
                const next = mockApplyRules(name, seg.rules);
                if (next.trim()) name = next;
                folders = folders.map((f) => {
                  const n = mockApplyRules(f, seg.rules);
                  return n.trim() && !/[/\\]/.test(n) && n !== "." && n !== ".." ? n : f;
                });
              } else if (seg.scope === "fileext") {
                const next = mockApplyRules(ext, seg.rules);
                if (next.trim() && !/[/\.]/.test(next)) ext = next;
              } else {
                for (const t of tag_changes) {
                  if (seg.scope !== "tags" && seg.scope !== t.field) continue;
                  if (t.new != null) t.new = mockApplyRules(t.new, seg.rules);
                }
              }
            }
          }
          // A cleanup that lands back on the old value is not a change.
          tag_changes = tag_changes.filter((t) => (t.old ?? null) !== (t.new ?? null));
          const file_name = `${name}.${ext}`;
          const targetDir = root && dir.startsWith(root + "/") ? `${[root, ...folders].join("/")}/` : dir;
          const target = `${targetDir}${file_name}`;
          const renamed = target !== c.path;
          if (!tag_changes.length && !renamed) return null;
          return {
            path: c.path,
            rename_to: renamed ? target : null,
            rename_root: c.rename_root || null,
            creates_folder: renamed && createsFolder(target),
            tag_changes,
            copy: !!c.copy,
          };
        })
        .filter(Boolean);
      const description = (args.plan.description || "").endsWith(" · cleaned up")
        ? args.plan.description
        : `${args.plan.description || ""} · cleaned up`;
      return Promise.resolve({
        description,
        changes,
        prune_empty_dirs: !!args.plan.prune_empty_dirs,
      });
    }
    case "preview_move": {
      if (maskError(args.mask)) return Promise.reject(maskError(args.mask));
      const changes = args.paths
        .map((p) => {
          const t = findTrack(p);
          if (!t || missingRequired(args.mask, t)) return null;
          const ext = p.slice(p.lastIndexOf("."));
          const rendered = args.mask
            .replace("%albumartist%", t.tags.albumartist || t.tags.artist || "")
            .replace("%artist%", t.tags.artist || "")
            .replace("%title%", t.tags.title || "")
            .replace("%album%", t.tags.album || "")
            .replace("%year%", t.tags.year || "")
            .replace("%track%", t.tags.track || "")
            .replace("%genre%", t.tags.genre || "");
          if (rendered.split("/").some((part) => !part.trim() || part === "..")) return null;
          // The destination the user picked, or the opened library (#153).
          const root = (args.destination || "/music").replace(/\/$/, "");
          return {
            path: p,
            rename_to: `${root}/${rendered}${ext}`,
            rename_root: root,
            creates_folder: createsFolder(`${root}/${rendered}${ext}`),
            tag_changes: [],
            copy: !!args.copy,
          };
        })
        .filter(Boolean);
      return Promise.resolve({
        description: `${args.copy ? "Copy" : "Reorganize"} by mask`,
        changes,
        prune_empty_dirs: !!args.pruneEmptyDirs && !args.copy,
        unrendered: tallyMissing(args.mask, args.paths),
      });
    }
    case "preview_live_edits": {
      const all = new Set([...(args.paths || []), ...(args.edits || []).map(edit => edit.path), ...(args.coverPaths || []), ...(args.covers || []).flatMap(item => item.paths), ...(args.basePlan?.changes || []).map(change=>change.path)]);
      const changes = [];
      const skipped = new Map();
      for (const path of all) {
        const track = findTrack(path); if (!track) continue;
        const tags = {...track.tags};
        for (const edit of args.edits || []) if (edit.path === path && !mockLockedFields.has(edit.field)) tags[edit.field] = edit.value || '';
        let name = path.slice(path.lastIndexOf('/')+1,path.lastIndexOf('.'));
        let ext = path.slice(path.lastIndexOf('.')+1);
        if ((args.paths || []).includes(path)) for (const group of args.groups || []) for (const segment of mockSegments(group)) {
          if (segment.scope === 'filename') name = mockApplyRules(name,segment.rules) || name;
          else if (segment.scope === 'fileext') ext = mockApplyRules(ext,segment.rules) || ext;
          else for (const field of Object.keys(tags)) {
            if (segment.scope !== 'tags' && segment.scope !== field) continue;
            if (mockLockedFields.has(field)) { skipped.set(field,(skipped.get(field)||0)+1); continue; }
            tags[field] = mockApplyRules(tags[field],segment.rules);
          }
        }
        const tag_changes = Object.entries(tags).filter(([field,value]) => (value||null)!==(track.tags[field]||null)).map(([field,value]) => ({field,old:track.tags[field]||null,new:value||null,invalid:field==='year' && value && !/^\d{4}(?:-|$)/.test(value)}));
        const next = path.slice(0,path.lastIndexOf('/')+1)+name+'.'+ext;
        let image = (args.coverPaths || []).includes(path) ? args.cover : null;
        for (const assignment of args.covers || []) if (assignment.paths.includes(path)) image=assignment.cover;
        const cover_change = args.basePlan?.changes?.find(change=>change.path===path)?.cover_change ?? mockImportedCoverChange(track, image, s.settings?.import_cover || "if-missing");
        if(tag_changes.length || next!==path || cover_change) changes.push({path,rename_to:next!==path?next:null,tag_changes,cover_change});
      }
      return Promise.resolve({description:(args.edits || []).length || (args.covers || []).length ? 'Edit tags' : 'Transform',changes,locked_skipped:[...skipped].map(([field,files])=>({field,files}))});
    }
    case "preview_numbering_dialog": {
      const sources=new Map((args.working?.changes||[]).map(change=>[change.path,new Map(change.tag_changes.map(edit=>[edit.field,edit.new]))]));
      const read=(path,field)=>sources.get(path)?.has(field)?sources.get(path).get(field):findTrack(path)?.tags?.[field];
      const groups=new Map(args.paths.map((path,i)=>[path,args.groups[i]]));
      const result=mockNumberingEdits(args.paths,read,path=>groups.get(path),args.options);
      const byPath=new Map();
      for(const edit of result.edits){
        if(mockLockedFields.has(edit.field))throw new Error('Unlock the numbering fields before continuing.');
        const old=findTrack(edit.path)?.tags?.[edit.field]??null;
        if(old===edit.value)continue;
        if(!byPath.has(edit.path))byPath.set(edit.path,[]);
        byPath.get(edit.path).push({field:edit.field,old,new:edit.value});
      }
      const preview={description:'Numbering',changes:[...byPath].map(([path,tag_changes])=>({path,rename_to:null,cover_change:null,tag_changes}))};
      return Promise.resolve({...result,plan:preview});
    }
    case "preview_tag_edits": {
      const byPath = {};
      for (const e of args.edits) {
        const t = findTrack(e.path);
        if (!t) continue;
        const old = t.tags[e.field] || null;
        const nv = e.value || null;
        if (old === nv) continue;
        (byPath[e.path] = byPath[e.path] || []).push({ field: e.field, old, new: nv });
      }
      // The release cover an import handed over (#207). The mock stands in for
      // the "if missing" default: a track already carrying one keeps it, so both
      // sides of the setting are reachable from a browser.
      const changes = Object.entries(byPath).map(([path, tag_changes]) => {
        const track = findTrack(path);
        const gets_cover = args.cover && !track?.cover;
        return {
          path,
          rename_to: null,
          tag_changes,
          cover_change: gets_cover ? { old: [], new: [args.cover] } : null,
        };
      });
      if (args.cover) {
        for (const p of args.paths || []) {
          if (changes.some((c) => c.path === p)) continue;
          const track = findTrack(p);
          if (track && !track.cover) {
            changes.push({ path: p, rename_to: null, tag_changes: [], cover_change: { old: [], new: [args.cover] } });
          }
        }
      }
      const covered = changes.filter((c) => c.cover_change).length;
      return Promise.resolve({
        description: covered ? `Edit tags + cover on ${plural(covered, "file", "files")}` : "Edit tags",
        changes,
      });
    }
    case "preview_clear_tags": {
      const changes = [];
      for (const p of args.paths) {
        const t = findTrack(p);
        if (!t) continue;
        const tag_changes = Object.entries(t.tags)
          .filter(([, v]) => v)
          .map(([field, old]) => ({ field, old, new: null }));
        if (tag_changes.length) changes.push({ path: p, rename_to: null, tag_changes, cover_change: null });
      }
      return Promise.resolve(plan("Clear tags", { code: "plan.clearTags" }, changes));
    }
    case "quick_write": return (async () => {
      // Separate simulated disk writes from the UI model and staged buffers.
      const batch = await mockInvoke('apply_plan', {plan:args.plan});
      const affected = new Set(args.plan.changes.map(change => change.path));
      const staged = args.stagedPlan ? structuredClone(args.stagedPlan) : null;
      for (const change of staged?.changes || []) {
        if (!affected.has(change.path)) continue;
        const track = findTrack(change.path);
        for (const field of change.tag_changes) field.old = track.tags[field.field] || null;
        if (change.cover_change) change.cover_change.old = structuredClone(track.coverSet || []);
      }
      return {batch, plan:staged, tracks:structuredClone(s.tracks.filter(track => affected.has(track.path)))};
    })();
    case "apply_plan": {
      s.redoPlans = [];
      s.historyPlans ||= new Map();
      const before = args.plan.changes.map(change => ({path:change.path, rename_to:change.rename_to, track:structuredClone(findTrack(change.path))}));
      for (const c of args.plan.changes) {
        const t = findTrack(c.path);
        if (!t) continue;
        if (c.rename_to) t.path = c.rename_to;
        if (c.cover_change) {
          t.coverSet = c.cover_change.new;
          t.has_cover = t.coverSet.length > 0;
          t.cover = t.has_cover ? t.cover || '#2f6f4f' : null;
        }
        for (const tc of c.tag_changes) t.tags[tc.field] = tc.new || "";
      }
      s.nextBatchId = (s.nextBatchId || 0) + 1;
      const batch = {id:s.nextBatchId, description:args.plan.description, applied_at:0};
      s.historyPlans.set(batch.id, {plan:structuredClone(args.plan), before});
      s.history.unshift(batch);
      return Promise.resolve(batch);
    }
    case "cancel_apply":
      return Promise.resolve();
    // BPM detection (#536): a tempo made up from the path, after a pause per
    // file long enough to see the progress and the Stop button.
    case "detect_bpm": {
      mockBpmCancel = false;
      return (async () => {
        const changes = [];
        let analysed = 0;
        let tooLong = 0;
        const minutes = s.settings?.bpm_max_minutes ?? 20;
        for (const p of args.paths) {
          if (mockBpmCancel) break;
          analysed += 1;
          const t = findTrack(p);
          if (!t) continue;
          if (minutes > 0 && (t.duration_secs || 0) > minutes * 60) {
            tooLong += 1;
            continue;
          }
          await new Promise((resolve) => setTimeout(resolve, 400));
          const hash = [...p].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7);
          const bpm = String(118 + (hash % 20));
          if ((t.tags.bpm || "") !== bpm) {
            changes.push({ path: p, rename_to: null, tag_changes: [{ field: "bpm", old: t.tags.bpm || null, new: bpm }], cover_change: null });
          }
        }
        return {
          plan: plan("Detect BPM", { code: "plan.detectBpm" }, changes),
          analysed,
          no_tempo: 0,
          too_long: tooLong,
          failed: [],
          cancelled: mockBpmCancel,
        };
      })();
    }
    case "cancel_detect_bpm":
      mockBpmCancel = true;
      return Promise.resolve();
    case "history":
      return Promise.resolve(s.history);
    case "take_journal_notice":
      return Promise.resolve(null);
    case "undo": {
      const index = args.batchId == null ? 0 : s.history.findIndex(batch => batch.id === args.batchId);
      const batch = index >= 0 ? s.history.splice(index, 1)[0] : null;
      const stored = batch && s.historyPlans?.get(batch.id);
      if (stored) {
        for (const old of stored.before) {
          const at = s.tracks.findIndex(track => track.path === (old.rename_to || old.path));
          if (at >= 0 && old.track) s.tracks[at] = structuredClone(old.track);
        }
        (s.redoPlans ||= []).push(stored.plan);
      }
      return Promise.resolve({kept:[]});
    }
    case "redo_count": return Promise.resolve(s.redoPlans?.length || 0);
    case "redo": return (async () => {
      const plan = s.redoPlans?.pop();
      if (!plan) return null;
      const remaining = s.redoPlans;
      const batch = await mockInvoke('apply_plan', {plan});
      s.redoPlans = remaining;
      return batch;
    })();
    case "check_import_order": return Promise.resolve(null);
    case "preview_cover_embed": {
      const changes = args.paths.map((p) => ({
        path: p,
        rename_to: null,
        tag_changes: [],
        cover_change: { old: [], new: [{ ...args.cover, kind: "front", description: args.cover.description || "" }] },
      }));
      return Promise.resolve(plan("Embed cover art", { code: "plan.embedCover" }, changes));
    }
    case 'artwork_optimiser_thumbnail': {
      const track = findTrack(args.target.path);
      const image = track?.coverSet?.find(image => image.kind === 'front')
        ?? (track?.cover ? mockCoverImage(track.cover, 'front') : null);
      return Promise.resolve(image ? `data:${image.mime};base64,${image.data_base64}` : null);
    }
    case 'scan_artwork_optimiser':
    case 'prepare_artwork_optimiser': {
      const phase = cmd === 'scan_artwork_optimiser' ? 'scan' : 'encode';
      const epoch = ++artworkOptimiserEpoch;
      const front = path => {
        const track = findTrack(path);
        return track?.coverSet?.find(image => image.kind === 'front')
          ?? (track?.cover ? mockCoverImage(track.cover, 'front') : null);
      };
      return new Promise(resolve => setTimeout(() => {
        if (epoch !== artworkOptimiserEpoch) return resolve(null);
        const total = args.paths?.length ?? args.targets.length;
        document.dispatchEvent(new CustomEvent('tagrex://artwork-optimiser', {
          detail: [args.request, { phase, done: 1, total, percent: 0 }],
        }));
        if (phase === 'scan') {
          const groups = new Map();
          let missing = 0;
          for (const path of args.paths) {
            const image = front(path);
            if (!image) { missing++; continue; }
            const hash = image.data_base64;
            if (!groups.has(hash)) groups.set(hash, {
              hash, before: 1_800_000, width: 2400, height: 2400, format: 'jpeg', has_alpha: false, paths: [],
            });
            groups.get(hash).paths.push(path);
          }
          resolve({ groups: [...groups.values()], missing, unsupported: 0, unreadable: 0, unsafe_pictures: 0 });
        } else {
          const changes = args.targets.map(({ path }) => {
            const old = findTrack(path).coverSet || [front(path)];
            const image = mockCoverImage('#475b7a', 'front');
            return { path, tag_changes: [], cover_change: { old, new: old.map(cover => cover.kind === 'front' ? image : cover) } };
          });
          const after = args.settings.format === 'png' ? 2_400_000 : Math.min(210_000, args.settings.target_bytes ?? Infinity);
          const outcomes = [...new Set(args.targets.map(target => target.hash))].map(hash => ({ hash, after }));
          resolve({ plan: plan('Optimise artwork', null, changes), outcomes });
        }
      }, 120));
    }
    case 'cancel_artwork_optimiser':
      artworkOptimiserEpoch++;
      return Promise.resolve();
    case "read_cover_summary": {
      // Mock: a track's `cover` colour becomes its image set (#56) — the front
      // cover, plus whatever `coverSet` a previous preview_cover_set left on it.
      const sets = args.paths.map((p) => {
        const t = findTrack(p);
        if (!t) return [];
        if (t.coverSet) return t.coverSet;
        return t.cover ? [mockCoverImage(t.cover, "front")] : [];
      });
      const total = sets.length;
      const with_cover = sets.filter((set) => set.length).length;
      const uniq = [];
      for (const set of sets) {
        if (!uniq.some((u) => JSON.stringify(u) === JSON.stringify(set))) uniq.push(set);
      }
      const distinct = uniq.length > 1;
      const shared_set = distinct ? [] : sets[0] || [];
      const samples = [];
      for (const set of sets) {
        const front = set.find((c) => c.kind === "front") || set[0];
        if (front && !samples.some((s) => JSON.stringify(s) === JSON.stringify(front))) {
          samples.push(front);
          if (samples.length === 3) break;
        }
      }
      return Promise.resolve({ total, with_cover, distinct, samples, shared_set });
    }
    // The whole image set at once (#56). The mock keeps it on the track so the
    // strip can be driven without a real tag write.
    case "preview_cover_set": {
      const changes = args.paths
        .map((p) => {
          const t = findTrack(p);
          if (!t) return null;
          const old = t.coverSet || (t.cover ? [mockCoverImage(t.cover, "front")] : []);
          if (JSON.stringify(old) === JSON.stringify(args.covers)) return null;
          t.coverSet = args.covers.map((c) => ({ ...c }));
          return {
            path: p,
            rename_to: null,
            tag_changes: [],
            cover_change: { old, new: args.covers },
          };
        })
        .filter(Boolean);
      return Promise.resolve({
        description: args.covers.length
          ? `Set ${plural(args.covers.length, "cover image", "cover images")}`
          : "Remove cover art",
        changes,
      });
    }
    case "preview_cover_remove": {
      const changes = args.paths
        .map((p) => {
          const t = findTrack(p);
          if (!t || !t.cover) return null;
          return { path: p, rename_to: null, tag_changes: [], cover_change: { old: [mockCoverImage(t.cover, "front")], new: [] } };
        })
        .filter(Boolean);
      return Promise.resolve(plan("Remove cover art", { code: "plan.removeCover" }, changes));
    }
    case "preview_remove_tag_block": {
      // Only the files that actually carry that block, as the backend does; the
      // snapshot is what undo would rebuild from, so the mock carries one too.
      const changes = args.paths
        .map((p) => {
          const t = findTrack(p);
          const block = (t?.tag_blocks || []).find((b) => b.kind === args.kind);
          if (!block) return null;
          return {
            path: p,
            rename_to: null,
            tag_changes: [],
            cover_change: null,
            block_changes: [
              {
                kind: block.kind,
                label: block.label,
                // ID3v1 is the one kind that comes back whole (#47) — the mock
                // says so too, so the warning path is reachable from a browser.
                // ID3v1 comes back whole from a rebuild, ID3v2 from its
                // journaled bytes (#206) — both are exact, for different reasons.
                exact: block.kind === "id3v1" || block.kind === "id3v2",
                lost_fields: [],
                lost_pictures: 0,
                old: { tags: { artist: t.tags.artist || "", title: t.tags.title || "" }, covers: [] },
                new: null,
              },
            ],
          };
        })
        .filter(Boolean);
      const label = changes[0]?.block_changes[0].label || args.kind;
      return Promise.resolve(
        plan(`Remove ${label} tag`, { code: "plan.removeBlock", args: { block: label } }, changes)
      );
    }
    case "preview_fix_encoding": {
      // The mock's tracks hold real Unicode, so the first two selected stand in
      // for files with Latin-1 text and an ID3v2 block.
      const changes = args.paths
        .filter((p) => (findTrack(p)?.tag_blocks || []).some((b) => b.kind === "id3v2"))
        .slice(0, 2)
        .map((p) => ({
          path: p,
          rename_to: null,
          tag_changes: [],
          cover_change: null,
          block_changes: [
            {
              kind: "id3v2",
              label: "ID3v2",
              exact: true,
              lost_fields: [],
              lost_pictures: 0,
              old: { tags: {}, covers: [] },
              new: { tags: {}, covers: [] },
              text_to_unicode: true,
            },
          ],
        }));
      return Promise.resolve(plan("Fix text encoding", { code: "plan.fixEncoding" }, changes));
    }
    case "tag_block_targets": {
      // The mock library is all MP3, so every MP3-capable block is on offer.
      return Promise.resolve({
        kinds: [
          { kind: "id3v2", label: "ID3v2" },
          { kind: "ape", label: "APE" },
          { kind: "id3v1", label: "ID3v1" },
        ],
        revisions: [
          { kind: "id3v23", label: "2.3" },
          { kind: "id3v24", label: "2.4" },
        ],
      });
    }
    case "preview_convert_tag_block": {
      const LABELS = { id3v2: "ID3v2", id3v1: "ID3v1", ape: "APE" };
      const changes = args.paths
        .map((p) => {
          const t = findTrack(p);
          const block = (t?.tag_blocks || []).find((b) => b.kind === args.from);
          if (!block) return null;
          const content = { tags: { ...t.tags }, covers: [] };
          // ID3v1's seven slots are the mock's stand-in for a lossy target, so
          // the "this would drop things" dialog is reachable from a browser.
          const lost_fields =
            args.to === "id3v1"
              ? Object.keys(t.tags).filter(
                  (f) => !["artist", "title", "album", "year", "genre", "comment", "track"].includes(f)
                )
              : [];
          const block_changes = [
            {
              kind: args.to,
              label: LABELS[args.to] || args.to,
              revision: args.revision || null,
              exact: args.to === "id3v1" || args.to === "id3v2",
              lost_fields,
              lost_pictures: 0,
              old: args.to === args.from ? content : null,
              new: content,
            },
          ];
          if (args.to !== args.from) {
            block_changes.push({
              kind: args.from,
              label: block.label,
              revision: null,
              exact: args.from === "id3v1" || args.from === "id3v2",
              lost_fields: [],
              lost_pictures: 0,
              old: content,
              new: null,
            });
          }
          return { path: p, rename_to: null, tag_changes: [], cover_change: null, block_changes };
        })
        .filter(Boolean);
      const target = LABELS[args.to] || args.to;
      const description =
        args.to === args.from
          ? args.revision
            ? `Convert to ID3v${args.revision === "id3v23" ? "2.3" : "2.4"}`
            : `Rewrite ${target} tag`
          : `Convert ${LABELS[args.from] || args.from} to ${target}`;
      return Promise.resolve({ description, changes });
    }
    case "export_cover": {
      // Pretend odd-indexed files have no cover so the skip path is exercised;
      // dedupe same-folder targets like the real backend does.
      const written = [];
      const seen = new Set();
      const skipped_no_cover = [];
      args.paths.forEach((p, i) => {
        if (i % 2 !== 0) {
          skipped_no_cover.push(p);
          return;
        }
        const dir = p.slice(0, p.lastIndexOf("/") + 1);
        const target = `${dir}${args.basename}.jpg`;
        if (!seen.has(target)) {
          seen.add(target);
          written.push(target);
        }
      });
      return Promise.resolve({ written, skipped_no_cover });
    }
    case "read_external_cover":
      // Browser mock: no sibling cover unless a test injects one.
      return Promise.resolve(mockInvoke.state?.externalCover ?? null);
    case "find_duplicates":
      // Mock: pretend the first track has a copy in a /dupes subfolder.
      return Promise.resolve(
        (mockInvoke.state?.tracks || []).slice(0, 1).map((t) => ({
          key: `${t.tags.artist} — ${t.tags.title}`,
          files: [
            { path: t.path, artist: t.tags.artist, title: t.tags.title, album: t.tags.album || "", duration_secs: 278, size_bytes: 8123456, bitrate_kbps: 320 },
            { path: `/music/dupes/${fileName(t.path)}`, artist: t.tags.artist, title: t.tags.title, album: t.tags.album || "", duration_secs: 278, size_bytes: 5242880, bitrate_kbps: 192 },
          ],
        })),
      );
    case "auto_align": {
      // Mock: an equal ISRC is an exact match (#54); otherwise fall back to an
      // exact title match, mirroring the backend. Returns { track, by_isrc }.
      const norm = (s) => (s || "").replace(/[^a-z0-9]/gi, "").toUpperCase();
      const titles = args.tracks.map((t) => t.title.toLowerCase());
      const isrcs = args.tracks.map((t) => norm(t.isrc));
      return Promise.resolve(
        args.paths.map((p) => {
          const t = findTrack(p);
          if (!t) return null;
          const localIsrc = norm(t.tags["isrc"]);
          const byIsrc = localIsrc ? isrcs.findIndex((c) => c && c === localIsrc) : -1;
          if (byIsrc >= 0) return { track: byIsrc, by_isrc: true };
          const i = titles.indexOf((t.tags.title || "").toLowerCase());
          return i >= 0 ? { track: i, by_isrc: false } : null;
        })
      );
    }
    // One file per group; the mock just says how many it would have written.
    case "export_playlists":
      return Promise.resolve(["/library/one.m3u", "/library/two.m3u"]);
    case "export_playlist":
    case "export_cue":
    case "export_csv":
    case "export_html":
    case "export_xml":
    case "export_report":
      // The real backend writes into the library root and returns the path.
      return Promise.resolve(`/music/${args.fileName}`);
    case "player_play":
      mockPlayer.current = args.path;
      mockPlayer.next = null;
      mockPlayer.restart(0);
      return Promise.resolve();
    case "player_set_next":
      if (mockPlayer.current && !mockPlayer.next) mockPlayer.next = args.path;
      return Promise.resolve();
    case "player_pause":
      if (mockPlayer.current && !mockPlayer.pausedAt) mockPlayer.pausedAt = Date.now();
      return Promise.resolve();
    case "player_resume":
      if (mockPlayer.pausedAt) {
        mockPlayer.restart(mockPlayer.position());
      }
      return Promise.resolve();
    case "player_stop":
    case "player_stop_and_wait":
      mockPlayer.current = null;
      mockPlayer.next = null;
      mockPlayer.pausedAt = 0;
      return Promise.resolve();
    case "player_seek":
      if (mockPlayer.current) mockPlayer.restart(args.secs);
      return Promise.resolve();
    case "player_set_volume":
      // Browser dev has no audio thread; just accept it so the UI path is live.
      mockPlayer.volume = args.level;
      return Promise.resolve();
    case "player_status":
      return Promise.resolve(mockPlayer.status());
    // The system's Now Playing (#218): no system to tell in a browser.
    case "media_session_update":
      return Promise.resolve();
    // The placeholder reference (#148). A trimmed stand-in: enough of each group
    // for the popover's grouping, filtering and insertion to be exercised in the
    // browser. The real list comes off the parser's own tables.
    case 'pattern_text_functions': return Promise.resolve(TEXT_FUNCTIONS);
    case 'pattern_function_layout': {
      const value=args.pattern;const spans=[];let quoted=false;
      for(let at=0;at<value.length;at++) {
        if(value[at]==="'"){quoted=!quoted;continue;}
        if(quoted||value[at]!=='$')continue;
        const call=readFunction(value,at);if(!call)continue;
        if(TEXT_FUNCTIONS.some(fn=>fn.key===call.key&&fn.args.length===call.args.length))spans.push({...call,start:at,display_args:call.args.map(argumentDisplay)});
        at=call.end-1;
      }
      return Promise.resolve(spans);
    }
    case 'build_pattern_function': {
      const original=args.original&&readFunction(args.original);
      if(original&&original.key===args.key&&original.args.every((value,index)=>argumentDisplay(value)===args.args[index]))return Promise.resolve(original.raw);
      return Promise.resolve(buildFunction(args.key,args.args,(original?.args||[]).map(raw=>({raw,value:argumentDisplay(raw)}))));
    }
    case "mask_placeholders":
      return Promise.resolve(
        [
          ["artist", "Track artist", "Tags", true, true],
          ["album", "Album title", "Tags", true, true],
          ["albumartist", "Album artist", "Tags", true, true],
          ["title", "Track title", "Tags", true, true],
          ["track", "Track number (pads to two digits)", "Tags", true, true],
          ["catalognumber", "Label catalogue number", "Tags", true, true],
          ["filename", "File name without the extension", "File", true, false],
          ["foldername", "Containing folder", "File", true, false],
          ["_bitrate", "Bitrate, kbps", "Technical", true, false],
          ["_length", "Duration, m:ss", "Technical", true, false],
          ["side", "Vinyl side letter, from the disc number", "Special", true, false],
          ["skip", "Matches and discards a run of text", "Special", false, true],
          // Functions (#73) are written `$name(…)`, not `%name%`, and one that
          // takes several arguments arrives with a slot per argument — both
          // shapes are here so the popover's insertion is exercised.
          ["upper", "$upper(x): UPPER CASE", "Functions", true, false, "$upper()"],
          [
            "substr",
            "$substr(x,from,to): characters from..to, counting from 1",
            "Functions",
            true,
            false,
            "$substr(,,)",
          ],
          // A group's rows have to stay together: the popover groups by
          // consecutive runs, so splitting them draws the heading twice (#202).
          ["if2", "$if2(x,fallback): x, or fallback when x is empty", "Logic", true, false, "$if2(,)"],
          ["div", "$div(a,b): a divided by b, empty when b is 0", "Math", true, false, "$div(,)"],
        ].map(([name, description, group, render, extract, token]) => {
          // The backend sends the catalogue keys beside the English (#268); the
          // mock builds them the same way so the popover's translated path is
          // the one the browser exercises.
          const groupKey = {
            Tags: "tag",
            File: "file",
            Technical: "technical",
            Special: "special",
            Functions: "function",
            Logic: "logic",
            Math: "math",
          }[group];
          return {
            token: token ?? `%${name}%`,
            name,
            description,
            code: `placeholder.${groupKey}.${name}`,
            group,
            group_code: `placeholder.group.${groupKey}`,
            render,
            extract,
          };
        })
      );
    // The import-field catalogue (#152). A trimmed stand-in — enough rows,
    // including the two-key release-id one, to drive the settings section.
    // Mask-defined columns (#150). The dev mock renders a couple of plain
    // placeholders so the column can be seen filling in; the real grammar is
    // mask.rs and this is not a second implementation of it.
    // Browser fixture for the ribbon's native formatting request. This only
    // substitutes plain placeholders; Rust tests verify the real recipe engine.
    case "preview_field_operations": {
      const operation = args.operations?.[0];
      if (!['format', 'extract'].includes(operation?.kind)) return Promise.reject('This browser fixture supports only field formatting and extraction.');
      const working = new Map((args.working?.changes || []).map(change => [change.path, change]));
      const tracks = s.tracks.map(track => {
        const tags = {...track.tags};
        for (const edit of working.get(track.path)?.tag_changes || []) {
          if (edit.new == null) delete tags[edit.field]; else tags[edit.field] = edit.new;
        }
        return {...track, tags};
      });
      const unrendered = [...(args.working?.unrendered || [])];
      const targets = [...String(operation.pattern).matchAll(/%([^%]+)%/g)].map(match => match[1]);
      // Fixture-only delimiter matching. Native Rust owns the actual grammar.
      const escape = text => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
      let expression = '^', at = 0;
      for (const match of String(operation.pattern).matchAll(/%([^%]+)%/g)) {
        expression += escape(operation.pattern.slice(at, match.index)) + '(.*?)';
        at = match.index + match[0].length;
      }
      expression += escape(operation.pattern.slice(at)) + '$';
      const renderPattern = operation.kind === 'extract' ? operation.source : operation.pattern;
      return renderMockColumn({pattern:renderPattern, paths:args.paths}, tracks).then(values => ({
        ...args.working, description:'Format fields', changes:(args.paths || []).map((path,index) => {
          const track = s.tracks.find(track => track.path === path);
          let assignments;
          if (operation.kind === 'format') assignments = [[operation.field, values[index]]];
          else {
            const match = values[index].match(new RegExp(expression));
            if (!match) { unrendered.push({field:'extraction pattern',files:1,paths:[path]}); assignments = []; }
            else assignments = targets.flatMap((field, index) => match[index + 1] ? [[field, match[index + 1]]] : []);
          }
          const edits = new Map((working.get(path)?.tag_changes || []).map(edit => [edit.field, edit]));
          for (const [field, value] of assignments) {
            if (mockLockedFields.has(field)) continue;
            edits.set(field, {field,old:track?.tags?.[field] ?? null,new:value || null});
          }
          return { ...working.get(path), path, rename_to:null, cover_change:null, block_changes:[], sidecar_renames:[], copy:false, folder_extras:[], tag_changes:[...edits.values()] };
        }), unrendered,
      }));
    }
    case "render_columns":
      return Promise.all((args.patterns || []).map((pattern) =>
        renderMockColumn({ pattern, paths: args.paths }, s.tracks).catch(() => null)));
    case "render_column":
      return renderMockColumn(args, s.tracks);
    case "import_fields":
      return Promise.resolve([
        ...[['title','Title'],['artist','Artist'],['album','Album'],['albumartist','Album artist'],
          ['track','Track number'],['tracktotal','Track total'],['disc','Disc number'],['disctotal','Disc total'],
          ['year','Year'],['genre','Genre'],['publisher','Label / publisher'],['catalognumber','Catalogue number'],
          ['isrc','ISRC'],['bpm','BPM'],['key','Key'],['url','Release webpage'],['media','Media type'],
          ['custom:RELEASECOUNTRY','Release country'],['custom:POSITION','Track position']]
          .map(([key,label])=>({keys:[key],label,code:'importField.'+key.replace('custom:','').toLowerCase()})),
        {keys:['custom:DISCOGS_RELEASE_ID','custom:MUSICBRAINZ_ALBUMID','custom:BEATPORT_RELEASE_ID','custom:BANDCAMP_ALBUM_URL','custom:SOUNDEO_RELEASE_URL'],label:'Release id',code:'importField.releaseid'},
      ]);
    case "saved_discogs_token":
      return Promise.resolve(mockInvoke.state?.token || "");
    case "save_discogs_token":
      mockInvoke.state = mockInvoke.state || {};
      mockInvoke.state.token = args.token;
      return Promise.resolve();
    // Beatport sign-in (#162). The real flow opens an OAuth window, which a
    // plain browser page can't do, so the mock just flips a flag — enough to
    // exercise the settings row and the "signed out" search gate.
    case "beatport_status":
      return Promise.resolve({
        authorized: !!mockInvoke.state?.beatport,
        username: mockInvoke.state?.beatport || "",
      });
    case "beatport_login":
      mockInvoke.state = mockInvoke.state || {};
      mockInvoke.state.beatport = "mock-dj";
      return Promise.resolve("mock-dj");
    case "beatport_logout":
      if (mockInvoke.state) mockInvoke.state.beatport = "";
      return Promise.resolve();
    case "beatport_token":
      return mockInvoke.state?.beatport
        ? Promise.resolve("mock-beatport-access-token")
        : Promise.reject("Not signed in to Beatport");
    // A stand-in shelf, not a copy of the backend's (#234 needed the group list
    // to be reachable in the browser at all). Two groups, with the shape the
    // real ones have — name, scope, note, rules — which is what the list and the
    // load path read.
    // The preset editor's live example (#394): the same segments the mock's
    // transforms run, over one string.
    case "transform_sample": {
      let out = args.text;
      for (const seg of mockSegments(args.group)) {
        const file = seg.scope === "filename" || seg.scope === "fileext";
        if (args.target === "filename" ? seg.scope === "filename" : !file) {
          out = mockApplyRules(out, seg.rules);
        }
      }
      return Promise.resolve(out);
    }
    case "builtin_action_groups":
      return Promise.resolve([
        {
          name: "Standard values",
          scope: "tags",
          note: "Collapse runs of whitespace and trim the ends.",
          rules: [
            { kind: "replace", from: "\\s+", to: " ", regex: true, style: "" },
            { kind: "replace", from: "^\\s+|\\s+$", to: "", regex: true, style: "" },
          ],
        },
        {
          name: "Lower case",
          scope: "filename",
          note: "Lower-case the file name.",
          rules: [{ kind: "case", from: "", to: "", regex: false, style: "lower" }],
        },
      ]);
    case "check_for_update":
      // `mockInvoke.state.update = { latest, installable }` stands in for a newer
      // release (#602); without it there is none.
      if (mockInvoke.state?.update) {
        return Promise.resolve({ current: "0.20.0", newer: true, ...mockInvoke.state.update });
      }
      return Promise.resolve(args.automatic ? null : { current: "0.20.0", latest: "0.20.0", newer: false });
    case "install_update":
      // There is no updater in a browser: a moment of "downloading", then the
      // error path, which is the only one the page can show.
      return new Promise((_, reject) => setTimeout(() => reject("Could not install the update: not in the app"), 800));
    case "open_releases_page":
      return Promise.resolve();
    case "load_settings":
      return Promise.resolve(
        mockInvoke.state?.settings || {
          proxy: "",
          rate_limit_per_min: 0,
          id3_v23: false,
          read_priority: [],
          cover_max_px: 0,
          cover_quality: 85,
          import_skip_fields: [],
          multi_value_separator: "",
          legacy_code_page: "",
          carry_sidecars: true,
          carry_folder_extras: true,
          portable_names: true,
        }
      );
    case "save_settings":
      mockInvoke.state = mockInvoke.state || {};
      mockInvoke.state.settings = args.settings;
      return Promise.resolve();
    case "open_provider_page":
      return Promise.resolve();
    case "provider_search":
      // MusicBrainz hits carry no cover in search and use MBID string ids (#33).
      if (args.source === "musicbrainz") {
        return Promise.resolve([
          { id: "aeb1c1c0-0000-0000-0000-000000000001", artist: "Various Artists", title: "La Bush", year: 1996, score: 1.0, thumb_url: null, cover_url: null, country: "BE", label: "Antler-Subway", format: "CD", catalog_number: "TOTH 006" },
        ]);
      }
      {
        // Fake a paginated Discogs response so "Load more" / Stop (#95/#96) can
        // be exercised in the browser mock: 23 hits total, sliced by page.
        const TOTAL = 23;
        const per = args.query?.per_page || 10;
        const page = args.query?.page || 1;
        const start = (page - 1) * per;
        const hits = [];
        for (let i = start; i < Math.min(start + per, TOTAL); i++) {
          const n = i + 1;
          hits.push({
            id: String(300000 + n),
            artist: "Various",
            title: `La Bush Vol. ${n}`,
            year: 1996,
            score: 1 - i * 0.01,
            thumb_url: "https://img/1t.jpg",
            cover_url: "https://img/1c.jpg",
            country: "Belgium",
            label: "Antler-Subway",
            format: n % 2 ? "Vinyl, LP" : "CD, Mixed",
            catalog_number: `TOTH ${String(n).padStart(3, "0")}`,
          });
        }
        // Media-type filter (#103): mirror the provider's `format` narrowing.
        const fmt = args.query?.format;
        return Promise.resolve(
          fmt ? hits.filter((h) => h.format.toLowerCase().includes(fmt.toLowerCase())) : hits
        );
      }
    case "provider_fetch_release":
      if (args.source === "musicbrainz") {
        return Promise.resolve({
          id: args.releaseId,
          artist: "Various Artists",
          title: "La Bush",
          year: 1996,
          genres: ["house", "techno"], // MusicBrainz genre tags; no styles
          styles: [],
          tracks: [
            { position: "1", artist: "The X Factor", title: "Desert Rain", duration_secs: 278 },
            { position: "2", artist: "Wish Mountain", title: "Radio", duration_secs: 142 },
          ],
          labels: [{ name: "Antler-Subway", catalog_number: "AS 5606" }],
          cover_image_url: `https://coverartarchive.org/release/${args.releaseId}/front`,
          // CAA reports no dimensions, so resolution won't show for MusicBrainz.
          images: [
            { url: `https://coverartarchive.org/release/${args.releaseId}/front`, width: 0, height: 0 },
          ],
        });
      }
      return Promise.resolve({
        id: args.releaseId,
        links: [ { name: "Various", kind: "artist", id: "194" }, { name: "Antler-Subway", kind: "label", id: "123" } ],
        artist: "Various",
        title: "La Bush - Music From The Temple Of House",
        year: 1996,
        genres: ["Electronic"],
        styles: ["Trance", "Tribal", "Techno"],
        // A two-disc set, so the browser path exercises the disc pass-through
        // (#146): Discogs states the disc in the position, and the count in the
        // format quantity.
        // Each disc under its own heading, so the browser path exercises the
        // tracklist sub-sections (#328); the section labels come off Discogs
        // `heading` rows the provider now preserves.
        tracks: [
          { position: "1-1", disc: 1, section: "CD1 — Temple Of House", artist: "The X Factor", title: "Desert Rain", duration_secs: 278 },
          { position: "1-2", disc: 1, section: "CD1 — Temple Of House", artist: "Wish Mountain", title: "Radio", duration_secs: 142 },
          { position: "2-1", disc: 2, section: "CD2 — The Vinyl Sessions", artist: "West Coast Connection", title: "Voodoo Rhythm", duration_secs: 321 },
        ],
        disc_total: 2,
        // Two catalogue numbers from the same label (#90) — exercises the picker.
        labels: [
          { name: "Antler-Subway", catalog_number: "AS 5606" },
          { name: "Antler-Subway", catalog_number: "7243 8 52174 2 5" },
        ],
        cover_image_url: "https://img.discogs.com/mock/front.jpg",
        // Discogs states per-image dimensions (#102): primary + two secondaries.
        images: [
          { url: "https://img.discogs.com/mock/front.jpg", width: 600, height: 594 },
          { url: "https://img.discogs.com/mock/back.jpg", width: 600, height: 590 },
          { url: "https://img.discogs.com/mock/cd.jpg", width: 500, height: 500 },
        ],
      });
    case "provider_fetch_image":
      // A tiny solid-color PNG so the release-view cover has something to show.
      return Promise.resolve({
        mime: "image/png",
        data_base64:
          "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGMQ7i39DwAD4QIVpEsIfQAAAABJRU5ErkJggg==",
      });
    case "preview_import": {
      const sideCounters = {}; // per-disc running track number for bare vinyl sides
      const changes = args.paths.slice(0, args.selection.tracks.length || args.paths.length).map((p, i) => {
        const t = findTrack(p);
        const rt = args.selection.tracks[i];
        const tag_changes = [
          { field: "album", old: t ? t.tags.album || null : null, new: args.selection.album },
        ];
        if (args.selection.year) tag_changes.push({field:'year',old:t?.tags.year||null,new:args.selection.year});
        if (args.selection.genre) {
          tag_changes.push({ field: "genre", old: t ? t.tags.genre || null : null, new: args.selection.genre });
        }
        if (args.selection.release_id) {
          const key = args.selection.source === "musicbrainz" ? "custom:MUSICBRAINZ_ALBUMID" : "custom:DISCOGS_RELEASE_ID";
          tag_changes.push({ field: key, old: t ? t.tags[key] || null : null, new: args.selection.release_id });
        }
        if (args.selection.label) {
          tag_changes.push({ field: "publisher", old: t ? t.tags.publisher || null : null, new: args.selection.label });
        }
        if (args.selection.catalog_number) {
          tag_changes.push({ field: "catalognumber", old: t ? t.tags.catalognumber || null : null, new: args.selection.catalog_number });
        }
        if (args.selection.media_type) {
          tag_changes.push({ field: "media", old: t ? t.tags.media || null : null, new: args.selection.media_type });
        }
        if (rt) {
          if (rt.position) tag_changes.push({field:'custom:POSITION',old:t?.tags['custom:POSITION']||null,new:rt.position});
          tag_changes.push({ field: "title", old: t ? t.tags.title || null : null, new: rt.title });
          tag_changes.push({ field: "artist", old: t ? t.tags.artist || null : null, new: rt.artist });
          // Mirror the backend: when the vinyl toggle is on and the position is a
          // side, map the side to a disc (overwriting a default disc) and restart
          // the track number per side; otherwise the plain number / row index.
          const parsed = args.vinylSidesToDisc ? parseVinylPosition(rt.position) : null;
          let num;
          if (parsed) {
            num = parsed.track ?? String((sideCounters[parsed.disc] = (sideCounters[parsed.disc] || 0) + 1));
            const curDisc = t ? t.tags.disc || null : null;
            if (curDisc !== parsed.disc) {
              tag_changes.push({ field: "disc", old: curDisc, new: parsed.disc });
            }
          } else {
            const digits = String(rt.position || "").match(/\d+$/);
            num = digits ? String(parseInt(digits[0], 10)) : String(i + 1);
          }
          const curTrack = t ? t.tags.track || null : null;
          if (curTrack !== num) {
            tag_changes.push({ field: "track", old: curTrack, new: num });
          }
        }
        return { path: p, rename_to: null, tag_changes };
      });
      // Named for the source the selection came from, as the backend does (#255).
      const src = args.selection?.source;
      const label =
        src === "musicbrainz"
          ? "Import MusicBrainz release"
          : src === "beatport"
            ? "Import Beatport release"
            : src === "discogs"
              ? "Import Discogs release"
              : "Import release";
      const denied = new Set(s.settings?.import_skip_fields || []);
      for (const change of changes) change.tag_changes = change.tag_changes.filter(field => !denied.has(field.field) && field.old !== field.new);
      return Promise.resolve({ description: label, changes: changes.filter(change => change.tag_changes.length) });
    }
    default:
      return Promise.reject(`unknown command: ${cmd}`);
  }
}

export { mockInvoke };
