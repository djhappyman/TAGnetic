const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)');
const snapshotDeadline = 48;
let current;
const indicators = new WeakMap();

export function canAnimateFolderTabs() {
  return !reducedMotion.matches && document.hasFocus();
}

export function folderTabIndicatorOrigin(rail, tab) {
  if (!rail || !tab || !canAnimateFolderTabs()) return null;
  return (indicators.get(rail)?.element || tab).getBoundingClientRect();
}

export function slideFolderTabIndicator(rail, origin, tab) {
  indicators.get(rail)?.stop();
  if (!origin || !tab || !rail.animate || tab.closest('.folder-tab-enter')) return;

  const edge = rail.getBoundingClientRect();
  const destination = tab.getBoundingClientRect();
  if (!origin.width || !destination.width) return;
  if (Math.abs(origin.left - destination.left) < 1 && Math.abs(origin.width - destination.width) < 1) return;

  const element = document.createElement('div');
  element.className = 'folder-tab-indicator';
  element.setAttribute('aria-hidden', 'true');
  rail.append(element);
  rail.classList.add('folder-tab-sliding');
  const frame = rect => ({
    transform: `translateX(${rect.left - edge.left}px)`,
    width: `${rect.width}px`,
  });
  const animation = element.animate([frame(origin), frame(destination)], {
    duration: 230, easing: 'cubic-bezier(.22,.75,.25,1)', fill: 'both',
  });
  const moving = {
    element,
    stop() {
      if (indicators.get(rail) !== moving) return;
      indicators.delete(rail);
      rail.classList.remove('folder-tab-sliding');
      animation.cancel();
      element.remove();
    },
  };
  indicators.set(rail, moving);
  void animation.finished.then(moving.stop, moving.stop);
}

export function crossfadeFolderPanel(panel, update) {
  if (current) {
    current.transition.skipTransition();
    current.commit();
  }
  if (!panel || !canAnimateFolderTabs()) {
    update();
    return;
  }
  if (!document.startViewTransition) {
    update();
    panel.animate?.([{ opacity: .5 }, { opacity: 1 }], { duration: 180, easing: 'ease-out' });
    return;
  }
  const root = document.documentElement;
  root.classList.add('folder-tab-crossfade');
  panel.classList.add('folder-tab-panel');
  let applied = false;
  let timer;
  const commit = () => {
    if (applied) return;
    applied = true;
    clearTimeout(timer);
    return update();
  };
  const transition = document.startViewTransition(commit);
  current = { transition, commit, panel };
  // A covered or throttled desktop webview can defer the old snapshot until
  // its next paint. The source and command scope must still switch promptly.
  timer = setTimeout(() => {
    if (applied) return;
    transition.skipTransition();
    commit();
    finish();
  }, snapshotDeadline);
  void transition.ready.catch(() => {});
  const finish = () => {
    if (current?.transition !== transition) {
      if (current?.panel !== panel) panel.classList.remove('folder-tab-panel');
      return;
    }
    current = undefined;
    panel.classList.remove('folder-tab-panel');
    root.classList.remove('folder-tab-crossfade');
  };
  void transition.finished.then(finish, finish);
}
