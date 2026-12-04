const repository = 'https://github.com/djhappyman/TAGnetic';
const latestReleaseApi = 'https://api.github.com/repos/djhappyman/TAGnetic/releases/latest';

function installersFor(release) {
  const version = /^personal-v(\d+\.\d+\.\d+)$/.exec(release?.tag_name)?.[1];
  if (!version || release.draft || release.prerelease || !Array.isArray(release.assets)) {
    throw new Error('No stable Tagnetic release is available');
  }

  const downloadBase = `${repository}/releases/download/${release.tag_name}/`;
  const assets = new Map(release.assets
    .filter(asset => asset?.state === 'uploaded' && asset.size > 0 &&
      typeof asset.name === 'string' && asset.browser_download_url === downloadBase + asset.name)
    .map(asset => [asset.name, asset.browser_download_url]));

  const prefix = `Tagnetic_${version}_`;
  const rpmPrefix = `Tagnetic-${version}-`;
  const rpm = suffix => [...assets.keys()].find(name =>
    name.startsWith(rpmPrefix) && name.endsWith(suffix) &&
    /^\d+$/.test(name.slice(rpmPrefix.length, -suffix.length)));

  const platforms = [
    ['Linux', [
      ['AppImage (x64)', prefix + 'amd64.AppImage'],
      ['DEB (x64)', prefix + 'amd64.deb'],
      ['DEB (ARM64)', prefix + 'arm64.deb'],
      ['RPM (x64)', rpm('.x86_64.rpm')],
      ['RPM (ARM64)', rpm('.aarch64.rpm')],
    ]],
    ['macOS', [
      ['Universal DMG (Apple Silicon and Intel)', prefix + 'universal.dmg'],
    ]],
    ['Windows', [
      ['Installer (x64)', prefix + 'x64-setup.exe'],
      ['Installer (ARM64)', prefix + 'arm64-setup.exe'],
    ]],
  ].map(([platform, packages]) => [platform, packages
    .filter(([, filename]) => assets.has(filename))
    .map(([label, filename]) => [label, assets.get(filename)])])
    .filter(([, packages]) => packages.length > 0);

  if (!platforms.length) throw new Error('No installers are available for this release');
  return { version, platforms, checksums: assets.get('SHA256SUMS.txt') };
}

function link(label, url) {
  const anchor = document.createElement('a');
  anchor.textContent = label;
  anchor.href = url;
  return anchor;
}

function renderInstallers(container, platforms, checksums) {
  for (const [platform, packages] of platforms) {
    const group = document.createElement('div');
    group.dataset.platform = platform.toLowerCase();
    const title = document.createElement('strong');
    title.textContent = platform;
    const options = document.createElement('ul');
    for (const [label, url] of packages) {
      const item = document.createElement('li');
      item.append(link(label, url));
      options.append(item);
    }
    group.append(title, options);
    container.append(group);
  }

  if (checksums) container.append(link('SHA-256 checksums', checksums));
  container.hidden = false;
}

const chooser = document.querySelector('[data-downloads]');
if (chooser) {
  const trigger = chooser.querySelector('summary');
  const panel = chooser.querySelector('.download-panel');
  const status = chooser.querySelector('[data-download-status]');
  const options = chooser.querySelector('[data-download-options]');
  let requested = false;

  async function loadInstallers() {
    if (requested) return;
    requested = true;
    status.hidden = false;
    status.textContent = 'Looking for the latest installers…';
    try {
      const response = await fetch(latestReleaseApi, { signal: AbortSignal.timeout(6000) });
      if (!response.ok) throw new Error('GitHub release lookup failed');
      const { version, platforms, checksums } = installersFor(await response.json());
      renderInstallers(options, platforms, checksums);
      status.textContent = `Version ${version}`;
    } catch {
      requested = false;
      status.textContent = 'Could not load installers. Get the latest release on GitHub.';
    }
  }

  chooser.setAttribute('data-enhanced', '');
  trigger.setAttribute('aria-controls', panel.id);
  let closeAttempt = 0;

  async function close() {
    if (!chooser.hasAttribute('data-visible')) return;
    const attempt = ++closeAttempt;
    if (panel.contains(document.activeElement)) trigger.focus({ preventScroll: true });
    chooser.removeAttribute('data-visible');
    panel.inert = true;
    const transitions = panel.getAnimations?.() ?? [];
    await Promise.allSettled(transitions.map(animation => animation.finished));
    if (attempt === closeAttempt && !chooser.hasAttribute('data-visible')) chooser.open = false;
  }

  function open() {
    chooser.open = true;
    panel.inert = false;
    // Establish the collapsed pose before starting the downward reveal.
    panel.getBoundingClientRect();
    chooser.setAttribute('data-visible', '');
    void loadInstallers();
  }

  if (chooser.open) open();
  trigger.addEventListener('click', event => {
    event.preventDefault();
    if (chooser.hasAttribute('data-visible')) void close();
    else open();
  });
  chooser.addEventListener('keydown', event => {
    if (event.key !== 'Escape' || !chooser.hasAttribute('data-visible')) return;
    event.preventDefault();
    void close();
  });
  chooser.addEventListener('focusout', event => {
    if (event.relatedTarget && !chooser.contains(event.relatedTarget)) void close();
  });
  document.addEventListener('click', event => {
    if (!trigger.contains(event.target) && !panel.contains(event.target)) void close();
  });
}
