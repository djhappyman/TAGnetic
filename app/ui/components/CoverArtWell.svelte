<script lang="ts">
  import { untrack } from 'svelte';
  import { artworkLightboxMotion } from '$lib/artwork-lightbox-motion';
  import * as Menu from '$lib/components/ui/dropdown-menu/index.js';
  import * as Dialog from '$lib/components/ui/dialog/index.js';
  import { Button } from '$lib/components/ui/button/index.js';
  import ArtworkCanvas from './ArtworkCanvas.svelte';
  import { decodeArtwork } from './artwork';
  import { t, tn } from '../js/i18n.js';
  type Image = { mime: string; data_base64: string; kind?: string; description?: string };
  type Model = { selected: number; loading: boolean; images: Image[]; mixed: boolean; withCover: number; external: boolean; canExport?: boolean; pendingArtwork?: boolean; readOnly?: boolean; emptyLabel?: string; action: (name: string) => void };
  let { initial }: { initial: Model } = $props();
  let model = $state.raw(untrack(() => initial));
  let active = $state(0);
  let menuOpen = $state(false);
  let lightbox = $state(false);
  let decoded = $state.raw<{ src: string; width: number; height: number } | null>(null);
  let failure = $state('');
  let thumbnail = $state<HTMLButtonElement>();
  let stage = $state<HTMLDivElement>();
  let opening = $state(false);
  let closing = false;
  let motion: ReturnType<typeof artworkLightboxMotion> | undefined;
  $effect(() => {
    if (!lightbox || !decoded || !stage) return;
    const host = stage;
    const frame = requestAnimationFrame(() => {
      const origin = thumbnail?.querySelector('img');
      if (origin) {
        motion = artworkLightboxMotion(host, origin);
        void motion.enter();
      }
      opening = false;
    });
    return () => { cancelAnimationFrame(frame); motion?.destroy(); motion = undefined; };
  });
  async function closePreview() {
    if (!lightbox || closing) return;
    closing = true;
    const version = ++generation;
    await motion?.exit();
    if (version === generation) lightbox = false;
    closing = false;
  }
  function outsideImage(event: MouseEvent) {
    if (event.detail === 0 || (event.target as Element).closest('.aw-tools, [data-slot="dialog-close"]')) return;
    const hero = stage?.querySelector('img')?.getBoundingClientRect();
    if (hero && (event.clientX < hero.left || event.clientX > hero.right || event.clientY < hero.top || event.clientY > hero.bottom)) void closePreview();
  }
  let generation = 0;
  let updateGeneration = 0;
  let prepared: { image: Image; src: string; width: number; height: number } | null = null;
  let returnFocus: HTMLElement | null = null;
  const image = $derived(model.images[active]);
  const uri = (image: Image) => `data:${image.mime};base64,${image.data_base64}`;
  export function invalidatePending() { updateGeneration++; }
  export async function update(next: Model, reset = true) {
    const version = ++updateGeneration;
    const nextImage = next.images[0];
    const sameImage = nextImage?.mime === image?.mime && nextImage?.data_base64 === image?.data_base64;
    if (nextImage && !sameImage) {
      const picture = await decodeArtwork(nextImage);
      if (version !== updateGeneration) return;
      prepared = { image: nextImage, src: uri(nextImage), width: picture.naturalWidth, height: picture.naturalHeight };
    }
    if (!nextImage) prepared = null;
    model = next;
    if (reset && !sameImage) { active = 0; menuOpen = false; lightbox = false; decoded = null; generation++; }
  }
  function action(name: string) { menuOpen = false; model.action(name); }
  async function preview() {
    if (!image || model.loading || lightbox && !failure) return;
    const current = image;
    const version = ++generation;
    returnFocus = thumbnail || null;
    opening = true;
    closing = false;
    failure = '';
    lightbox = true;
    if (prepared?.image.mime === current.mime && prepared.image.data_base64 === current.data_base64) {
      decoded = { src: prepared.src, width: prepared.width, height: prepared.height };
      return;
    }
    decoded = null;
    try {
      const picture = await decodeArtwork(current);
      if (version !== generation || !lightbox) return;
      decoded = { src: uri(current), width: picture.naturalWidth, height: picture.naturalHeight };
    } catch {
      if (version === generation && lightbox) { failure = t('artwork.failed'); opening = false; }
    }
  }
  // Canvas rotates its own inspection view; this preview never stages rotation.
  function previewRotation() {}
  function menuAction(name: string) { if (menuOpen) action(name); }
</script>

<div class="cover-compact" aria-busy={model.loading}>
  <div class="cover-compact-header">
    <h2>{t('editor.coverArt')}</h2>
    <Menu.Root bind:open={menuOpen}>
      <Menu.Trigger class="cover-edit icon" aria-label={t('action.edit')} disabled={!model.selected || model.loading || model.readOnly}>
        <svg class="ico" aria-hidden="true" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5"><path d="m13.5 3.5 3 3M4 13l9.5-9.5a2.1 2.1 0 0 1 3 3L7 16l-4 1z"/></svg>
      </Menu.Trigger>
      <Menu.Content class="cover-edit-menu" align="end" sideOffset={5}>
        <Menu.Item data-cover="replace" onSelect={() => menuAction('replace')}>{t('cover.replace')}</Menu.Item>
        <Menu.Item data-cover="export" disabled={!(model.canExport ?? !!model.withCover)} onSelect={() => menuAction('export')}>{t(model.pendingArtwork ? 'cover.exportSaved' : 'cover.export')}</Menu.Item>
        <Menu.Item data-cover="optimise" disabled={!model.withCover} onSelect={() => menuAction('optimise')}>{t('cover.optimise')}</Menu.Item>
        <Menu.Item data-cover="remove" disabled={!model.withCover} onSelect={() => menuAction('remove')}>{model.mixed ? t('cover.removeAll') : t('action.remove')}</Menu.Item>
        {#if model.external}<Menu.Item data-cover="external" onSelect={() => menuAction('external')}>{t('cover.useFolder')}</Menu.Item>{/if}
      </Menu.Content>
    </Menu.Root>
  </div>
  {#if image}
    <button type="button" class="cover-main-image" bind:this={thumbnail} aria-label={t('artwork.title')} disabled={model.loading} onclick={preview}>
      <img src={uri(image)} alt={model.mixed ? t('cover.multiple') : image.description || t('cover.frontCover')} draggable="false" />
    </button>
    <p class="cover-compact-note" aria-hidden={!model.mixed && model.selected <= 1}>
      {#if model.mixed}{t('cover.multiple')} · {t('cover.withCover', { with_cover: model.withCover, n: model.selected })}
      {:else if model.selected > 1}{t('cover.sharedAcross', { files: tn('unit.file', model.selected) })}{/if}
    </p>
  {:else}
    <button type="button" class="cover-empty-target" disabled={!model.selected || model.loading || model.readOnly} onclick={() => action('replace')}>
      <svg class="ico" aria-hidden="true"><use href="#i-image"/></svg>
      <span>{model.loading ? t('cover.loading') : model.emptyLabel ?? (model.selected ? t('cover.noCover') : t('cover.noSelection'))}</span>
      {#if model.loading}
        <progress class="cover-preview-progress" aria-label={t('cover.loading')}></progress>
      {:else if !model.readOnly}
        <small>{model.selected ? t('cover.replace') : t('cover.selectToEdit')}</small>
      {/if}
    </button>
  {/if}
</div>
<Dialog.Root open={lightbox} onOpenChange={(open) => { if (!open) void closePreview(); }}>
  <Dialog.Content class="cover-lightbox" data-artwork-ui overlayProps={{ class: "cover-lightbox-veil" }} onclick={outsideImage} onEscapeKeydown={(event) => { event.preventDefault(); event.stopPropagation(); void closePreview(); }} onCloseAutoFocus={(event) => { event.preventDefault(); if (returnFocus?.isConnected) returnFocus.focus({ preventScroll: true }); }}>
    <Dialog.Title class="sr-only">{t('editor.coverArt')}</Dialog.Title>
    <Dialog.Description class="sr-only">{t('artwork.canvas')}</Dialog.Description>
    <div class="cover-lightbox-stage" bind:this={stage} style:opacity={opening ? 0 : 1}>
      {#if decoded}
        <ArtworkCanvas src={decoded.src} width={decoded.width} height={decoded.height} label={t('editor.coverArt')} fitOnMount onrotate={previewRotation} />
      {:else if failure}<p role="alert">{failure}</p><Button variant="outline" onclick={preview}>{t('artwork.retry')}</Button>
      {/if}
    </div>
  </Dialog.Content>
</Dialog.Root>
