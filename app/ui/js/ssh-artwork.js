import { hydratePlanResponse } from './plan-codec.js';
import { captureRemoteTool, captureRemoteTools } from './workspace-source.js';

let active = null;
const commands = new Map([
  ['scan_artwork_optimiser', 'scan'],
  ['prepare_artwork_optimiser', 'prepare'],
  ['artwork_optimiser_thumbnail', 'thumbnail'],
  ['cancel_artwork_optimiser', 'cancel'],
]);
const scanCounts = ['missing', 'unsafe_pictures', 'unsupported', 'unreadable'];
const call = (scope, action, request, args = {}) =>
  scope.call('desktop.artwork_job', {...args, action, request});

function combineScans(results) {
  const groups = new Map();
  const totals = Object.fromEntries(scanCounts.map(key => [key, 0]));
  for (const result of results) {
    for (const key of scanCounts) totals[key] += result[key];
    for (const group of result.groups) {
      const existing = groups.get(group.hash);
      if (existing) existing.paths.push(...group.paths);
      else groups.set(group.hash, {...group, paths:[...group.paths]});
    }
  }
  return {...totals, groups:[...groups.values()]};
}

function combineReviews(results) {
  if (results.length === 1) return results[0];
  const outcomes = new Map();
  const changes = [];
  const reviews = [];
  for (const {plan, outcomes:batch} of results) {
    changes.push(...plan.changes);
    if (plan.changes.length) reviews.push({
      ...plan.sshArtworkReview, paths:plan.changes.map(change => change.path),
    });
    for (const outcome of batch) {
      if (outcome.after != null || !outcomes.has(outcome.hash)) outcomes.set(outcome.hash, outcome);
    }
  }
  return {plan:{...results[0]?.plan, changes, sshArtworkReviews:reviews}, outcomes:[...outcomes.values()]};
}

async function optimise(action, options) {
  const targets = new Map(options.targets?.map(target => [target.path, target]));
  const selection = options.paths ?? [...targets.keys()];
  const groups = captureRemoteTools(selection);
  const job = {cancelled:false, cancel:null};
  active = job;
  let complete = 0;
  const results = [];
  try {
    for (const {scope, paths} of groups) {
      if (job.cancelled || !scope.isCurrent()) throw new Error('The SSH artwork review was stopped.');
      const key = crypto.getRandomValues(new Uint32Array(4)).join('-');
      job.cancel = () => call(scope, 'cancel', key);
      const args = action === 'scan' ? {paths} : {
        targets:paths.map(path => targets.get(path)), settings:options.settings,
      };
      await call(scope, action, key, args);
      if (job.cancelled) await job.cancel().catch(() => {});
      for (;;) {
        const response = await call(scope, 'status', key);
        if (response.status === 'complete') {
          results.push(hydratePlanResponse(response.output));
          break;
        }
        if (response.status === 'failed') throw new Error(response.message);
        if (!scope.isCurrent()) {
          await job.cancel().catch(() => {});
          throw new Error('The SSH artwork review was stopped.');
        }
        if (response.progress) {
          const done = complete + response.progress.done;
          const progress = {...response.progress, done, total:selection.length,
            percent:Math.min(100, Math.floor(100 * done / selection.length))};
          document.dispatchEvent(new CustomEvent('tagrex://artwork-optimiser', {
            detail:[options.request, progress],
          }));
        }
        await new Promise(resolve => setTimeout(resolve, 125));
      }
      complete += paths.length;
    }
    if (job.cancelled) throw new Error('The SSH artwork review was stopped.');
    return action === 'scan' ? combineScans(results) : combineReviews(results);
  } finally {
    if (active === job) active = null;
  }
}

export function invokeRemoteArtwork(command, options) {
  const action = commands.get(command);
  if (!action) return;
  if (action === 'cancel') {
    if (!active) return Promise.resolve();
    active.cancelled = true;
    return active.cancel?.().catch(() => {}) ?? Promise.resolve();
  }
  if (action === 'thumbnail') {
    const scope = captureRemoteTool(options.target.path);
    if (!scope) return Promise.reject(new Error('Open the approved SSH folder to load this cover.'));
    return call(scope, action, undefined, options);
  }
  return optimise(action, options);
}
