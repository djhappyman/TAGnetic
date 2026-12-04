const dialog = document.querySelector('.lightbox');
const stage = dialog.querySelector('.lightbox-image');
const toolbar = dialog.querySelector('.lightbox-tools');
const title = dialog.querySelector('h2');
const zoomLevel = toolbar.querySelector('output');
const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)');
const image = new Image();
image.draggable = false;
stage.append(image);

let thumbnail;
let trigger;
let animation;
let baseScale = 1;
let view;
let atFit = true;
let opening = false;
let closing = false;
let drag;
let dragged = false;
let wheelFrame = 0;
let wheelDelta = 0;

function fitScale(angle) {
  const quarterTurn = Math.abs(Math.round(angle / 90)) % 2;
  const width = quarterTurn ? image.naturalHeight : image.naturalWidth;
  const height = quarterTurn ? image.naturalWidth : image.naturalHeight;
  return Math.min(stage.clientWidth / width, stage.clientHeight / height, 1);
}

function transform({ x, y, angle, scale }) {
  return `translate(${x}px, ${y}px) rotate(${angle}deg) scale(${scale / baseScale})`;
}

function thumbnailPose() {
  if (!thumbnail?.isConnected || !image.offsetWidth || !image.offsetHeight) return;
  const from = thumbnail.getBoundingClientRect();
  if (!from.width || !from.height || from.bottom <= 0 || from.top >= innerHeight) return;
  const host = stage.getBoundingClientRect();
  return new DOMMatrix()
    .translate(from.left + from.width / 2 - (host.left + host.width / 2),
      from.top + from.height / 2 - (host.top + host.height / 2))
    .scaleNonUniform(from.width / image.offsetWidth, from.height / image.offsetHeight)
    .toString();
}

function animateImage(from, to, duration, fade = false) {
  animation?.cancel();
  const end = fade ? { transform: to, opacity: 0 } : { transform: to };
  animation = image.animate([{ transform: from }, end], {
    duration, easing: 'cubic-bezier(.25,.65,.24,1)', fill: 'both',
  });
  const current = animation;
  return current.finished.catch(() => {}).then(() => current);
}

function updateView(next, duration = 240) {
  const from = getComputedStyle(image).transform;
  animation?.cancel();
  view = next;
  const to = transform(view);
  image.style.transform = to;
  zoomLevel.value = `${Math.round(view.scale * 100)}%`;
  if (duration && !reducedMotion.matches && from !== to) {
    void animateImage(from, to, duration).then(current => {
      if (animation === current && !closing) current.cancel();
    });
  }
}

function reset() {
  atFit = true;
  updateView({ ...view, x: 0, y: 0, scale: fitScale(view.angle) });
}

function zoom(scale, x = 0, y = 0, duration = 240) {
  const fit = fitScale(view.angle);
  const next = Math.max(Math.min(fit * .25, .1), Math.min(16, scale));
  const factor = next / view.scale;
  atFit = Math.abs(next - fit) < .001;
  updateView({ ...view, scale: next, x: x - (x - view.x) * factor, y: y - (y - view.y) * factor }, duration);
}

function zoomStep(direction) {
  const fit = fitScale(view.angle);
  const steps = [fit * .25, fit * .5, fit, 1, 1.5, 2, 3, 4, 6, 8, 12, 16];
  const next = direction > 0
    ? steps.find(step => step > view.scale + .01)
    : steps.findLast(step => step < view.scale - .01);
  if (next !== undefined) zoom(next);
}

function rotate(direction) {
  const angle = view.angle + direction * 90;
  updateView({ ...view, angle, scale: atFit ? fitScale(angle) : view.scale });
}

function showTools(visible) {
  toolbar.inert = !visible;
  toolbar.toggleAttribute('data-visible', visible);
}

async function show(button) {
  if (opening || dialog.open) return;
  opening = true;
  const origin = button.querySelector('img');
  image.alt = origin.alt;
  image.src = origin.currentSrc || origin.src;
  try {
    await image.decode();
  } catch {
    return;
  } finally {
    opening = false;
  }

  trigger = button;
  thumbnail = origin;
  title.textContent = button.dataset.lightbox;
  dialog.showModal();
  baseScale = fitScale(0);
  image.style.width = `${image.naturalWidth * baseScale}px`;
  image.style.height = `${image.naturalHeight * baseScale}px`;
  atFit = true;
  updateView({ x: 0, y: 0, angle: 0, scale: baseScale }, 0);
  const from = thumbnailPose();
  if (from && !reducedMotion.matches) {
    void animateImage(from, transform(view), 235).then(current => {
      if (animation === current && !closing) current.cancel();
    });
  }
  thumbnail.setAttribute('data-preview-origin', '');
  dialog.setAttribute('data-visible', '');
  showTools(true);
}

async function close() {
  if (!dialog.open || closing) return;
  closing = true;
  cancelAnimationFrame(wheelFrame);
  wheelFrame = 0;
  wheelDelta = 0;
  const current = getComputedStyle(image).transform;
  const destination = thumbnailPose();
  dialog.removeAttribute('data-visible');
  if (!reducedMotion.matches) {
    await animateImage(current, destination || current, 180, !destination);
  }
  animation?.cancel();
  dialog.close();
}

function insideImage(event) {
  const { left, right, top, bottom } = image.getBoundingClientRect();
  return event.clientX >= left && event.clientX <= right && event.clientY >= top && event.clientY <= bottom;
}

stage.addEventListener('pointerdown', event => {
  dragged = false;
  if (closing || drag || (event.button !== 0 && event.button !== 1) || !insideImage(event)) return;
  const current = new DOMMatrix(getComputedStyle(image).transform);
  const angle = Math.atan2(current.b, current.a) * 180 / Math.PI;
  updateView({ x: current.e, y: current.f, angle: angle + Math.round((view.angle - angle) / 360) * 360,
    scale: Math.hypot(current.a, current.b) * baseScale }, 0);
  drag = { id: event.pointerId, x: event.clientX, y: event.clientY, view };
  stage.setPointerCapture(event.pointerId);
});

stage.addEventListener('pointermove', event => {
  if (closing || !drag || event.pointerId !== drag.id) return;
  const x = event.clientX - drag.x;
  const y = event.clientY - drag.y;
  if (!dragged && Math.hypot(x, y) <= 3) return;
  dragged = true;
  atFit = false;
  stage.classList.add('dragging');
  showTools(true);
  updateView({ ...drag.view, x: drag.view.x + x, y: drag.view.y + y }, 0);
});

for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) {
  stage.addEventListener(type, () => {
    drag = undefined;
    stage.classList.remove('dragging');
  });
}

stage.addEventListener('wheel', event => {
  if (closing) return;
  event.preventDefault();
  const units = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? stage.clientHeight : 1;
  wheelDelta += Math.max(-180, Math.min(180, event.deltaY * units));
  if (wheelFrame) cancelAnimationFrame(wheelFrame);
  wheelFrame = requestAnimationFrame(() => {
    const host = stage.getBoundingClientRect();
    zoom(view.scale * Math.exp(-wheelDelta * .0025),
      event.clientX - host.left - host.width / 2, event.clientY - host.top - host.height / 2, 115);
    wheelFrame = 0;
    wheelDelta = 0;
    showTools(true);
  });
}, { passive: false });

const actions = {
  out: () => zoomStep(-1),
  in: () => zoomStep(1),
  left: () => rotate(-1),
  right: () => rotate(1),
  fit: reset,
};

toolbar.addEventListener('click', event => {
  const control = event.target.closest('[data-view]');
  if (control && !closing) actions[control.dataset.view]();
});
dialog.addEventListener('keydown', event => {
  if (closing || event.altKey || event.ctrlKey || event.metaKey) return;
  const keys = { '+': 'in', '=': 'in', '-': 'out', '0': 'fit', r: 'right', R: 'left' };
  const action = keys[event.key];
  if (!action && event.key !== '1') return;
  event.preventDefault();
  if (action) actions[action]();
  else zoom(1);
  showTools(true);
});
stage.addEventListener('dblclick', () => {
  if (!dragged && !closing) {
    reset();
    showTools(true);
  }
});
dialog.addEventListener('click', event => {
  if (event.target === dialog || (event.target === stage && !dragged && !insideImage(event))) void close();
  else if (event.target === stage && !dragged && event.detail === 1 && !closing) showTools(toolbar.inert);
});
dialog.querySelector('.lightbox-close').addEventListener('click', close);
dialog.addEventListener('cancel', event => {
  event.preventDefault();
  void close();
});
dialog.addEventListener('close', () => {
  thumbnail?.removeAttribute('data-preview-origin');
  trigger?.focus({ preventScroll: true });
  closing = false;
});
window.addEventListener('resize', () => {
  if (dialog.open && !closing && atFit) reset();
});
reducedMotion.addEventListener('change', () => {
  if (reducedMotion.matches) animation?.cancel();
});

if (dialog.showModal) {
  for (const button of document.querySelectorAll('[data-lightbox]')) {
    button.addEventListener('click', () => void show(button));
    button.disabled = false;
  }
}
