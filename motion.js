import { animate, scroll } from './assets/motion-vendor.js';

const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)');
const easeOut = [0.22, 1, 0.36, 1];
let cleanUp = () => {};

function configureMotion() {
  cleanUp();
  if (reducedMotion.matches || !Element.prototype.animate) return;

  const animations = new Map();
  const subscriptions = [];
  const animatedStyles = new Map();

  function track(element, keyframes, options) {
    if (!element) return;
    if (!animatedStyles.has(element)) animatedStyles.set(element, {
      opacity: element.style.opacity,
      transform: element.style.transform,
    });
    animations.get(element)?.stop();
    const animation = animate(element, keyframes, options);
    animations.set(element, animation);
    return animation;
  }

  const hero = document.querySelector('[data-hero]');
  const heroCopy = document.querySelector('[data-hero-copy]');
  const heroShot = document.querySelector('[data-hero-shot]');
  track(heroCopy, {
    transform: ['translateY(14px)', 'translateY(0)'],
    opacity: [0.82, 1],
  }, { duration: 0.65, ease: easeOut });
  track(heroShot, {
    transform: ['translateY(22px) scale(0.985)', 'translateY(0) scale(1)'],
    opacity: [0.78, 1],
  }, { duration: 0.8, delay: 0.08, ease: easeOut });

  const backdrop = document.querySelector('[data-hero-backdrop]');
  if (hero && backdrop) {
    const parallax = track(backdrop, {
      transform: ['translateY(0)', 'translateY(clamp(10px, 2vw, 24px))', 'translateY(clamp(40px, 8vw, 96px))'],
      opacity: [1, 1, 0],
    }, { autoplay: false, duration: 1, ease: 'linear', times: [0, .25, 1] });
    subscriptions.push(scroll(parallax, { target: hero, offset: ['start start', 'end start'] }));
  }

  if ('IntersectionObserver' in window) {
    const featureEntries = document.querySelectorAll('.feature-list > li');
    const revealThreshold = 0.2;
    const observer = new IntersectionObserver(entries => {
      for (const entry of entries) {
        if (entry.intersectionRatio >= revealThreshold) {
          entry.target.dataset.reveal = 'shown';
        } else if (!entry.isIntersecting && entry.boundingClientRect.top >= innerHeight) {
          entry.target.dataset.reveal = 'waiting';
        }
      }
    }, { threshold: [0, revealThreshold] });
    for (const entry of featureEntries) {
      entry.dataset.reveal = 'waiting';
      observer.observe(entry);
    }
    subscriptions.push(() => {
      observer.disconnect();
      for (const entry of featureEntries) delete entry.dataset.reveal;
    });
  }

  cleanUp = () => {
    for (const unsubscribe of subscriptions) unsubscribe();
    for (const animation of animations.values()) animation.cancel();
    for (const [element, styles] of animatedStyles) Object.assign(element.style, styles);
    cleanUp = () => {};
  };
}

reducedMotion.addEventListener('change', configureMotion);
configureMotion();
