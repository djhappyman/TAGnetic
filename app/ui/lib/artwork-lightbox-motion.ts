// The same fitted image flies in and remains the interactive canvas image.
// Matching the animation's final transform to its inline transform avoids a
// decode, texture upload or painted gap at the handoff.
export function artworkLightboxMotion(stage: HTMLElement, origin: HTMLImageElement) {
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  const originVisibility = origin.style.visibility;
  const hero = stage.querySelector<HTMLImageElement>('.aw-hero');
  let animation: Animation | undefined;

  function settle() {
    const current = animation;
    animation = undefined;
    current?.cancel();
    delete stage.dataset.previewMotion;
  }

  function thumbnailPose() {
    if (!hero || !origin.isConnected || !hero.offsetWidth || !hero.offsetHeight) return;
    const from = origin.getBoundingClientRect();
    if (!from.width || !from.height) return;
    const host = stage.getBoundingClientRect();
    const x = (from.left + from.width / 2) - (host.left + host.width / 2);
    const y = (from.top + from.height / 2) - (host.top + host.height / 2);
    return new DOMMatrix()
      .translate(x, y)
      .scaleNonUniform(from.width / hero.offsetWidth, from.height / hero.offsetHeight)
      .toString();
  }

  async function run(from: string, to: string, entering: boolean) {
    if (!hero?.animate || reduced.matches) return;
    origin.style.visibility = 'hidden';
    stage.dataset.previewMotion = '';
    animation = hero.animate(
      [{ transform: from }, { transform: to }],
      { duration: entering ? 235 : 180, easing: 'cubic-bezier(.25,.65,.24,1)', fill: 'both' },
    );
    const current = animation;
    await current.finished.catch(() => {});
    if (animation === current && entering) settle();
  }

  reduced.addEventListener('change', settle);
  window.addEventListener('resize', settle);
  stage.addEventListener('pointerdown', settle);
  stage.addEventListener('wheel', settle, { passive: true });
  return {
    enter() {
      if (!hero || reduced.matches) return;
      const pose = thumbnailPose();
      if (pose) return run(pose, getComputedStyle(hero).transform, true);
    },
    exit() {
      if (!hero || reduced.matches) return;
      const current = getComputedStyle(hero).transform;
      const pose = thumbnailPose();
      settle();
      if (pose) return run(current, pose, false);
    },
    destroy() {
      settle();
      origin.style.visibility = originVisibility;
      stage.removeEventListener('wheel', settle);
      stage.removeEventListener('pointerdown', settle);
      reduced.removeEventListener('change', settle);
      window.removeEventListener('resize', settle);
    },
  };
}
