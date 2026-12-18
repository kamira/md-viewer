// Images the backend held back for their size: each shows a note in its place,
// with a button that loads it after all.

import { sizeText, t } from './i18n';

/** As the backend sends it in the page. */
export interface BlockedImage {
  /** The image's place in the document's list: the last part of its URL. */
  index: number;
  bytes: number;
  /** As the image's header gives them; absent when it gives none (SVG). */
  dimensions?: { width: number; height: number } | null;
  /**
   * Too many bytes, or too many pixels to decode, alone or with the document's
   * other images; or an image whose size its header did not give.
   */
  reason: 'tooLarge' | 'totalTooLarge' | 'tooManyPixels' | 'totalTooManyPixels' | 'unknownSize';
}

/**
 * The index in an image URL the backend wrote: `http://mdimg.localhost/{tab}/{token}/{index}`,
 * or `mdimg://localhost/…` off Windows. The backend removes such URLs that the
 * document wrote itself, so every one in the page is its own.
 */
export function imageIndex(src: string | null): number | undefined {
  const match = /^(?:http:\/\/mdimg\.localhost|mdimg:\/\/localhost)\/\d+\/[0-9a-f]+\/(\d+)$/i.exec(src ?? '');
  return match ? Number(match[1]) : undefined;
}

/** What each note stands for, to say it again in another language. */
const held = new WeakMap<HTMLElement, BlockedImage>();
let ids = 0;

function noteText(image: BlockedImage): string {
  const { reason, dimensions } = image;
  if (reason === 'unknownSize') return t('imageUnknownSize');
  if ((reason === 'tooManyPixels' || reason === 'totalTooManyPixels') && dimensions) {
    const width = dimensions.width.toLocaleString();
    const height = dimensions.height.toLocaleString();
    return t(reason === 'totalTooManyPixels' ? 'imageTotalTooManyPixels' : 'imageTooManyPixels', { width, height });
  }
  const size = sizeText(image.bytes);
  const total = reason === 'totalTooLarge' || reason === 'totalTooManyPixels';
  return t(total ? 'imageTotalTooLarge' : 'imageTooLarge', { size });
}

/**
 * Puts a note in the place of each held-back image under `root`, before the
 * page shows it: `root` is to be a template's content, where an image does not
 * load yet. `load` asks the backend for an image; once it agrees, the image
 * takes its note's place.
 */
export function holdBackImages(
  root: ParentNode,
  blocked: readonly BlockedImage[],
  load: (index: number) => Promise<boolean>,
): void {
  if (blocked.length === 0) return;
  const byIndex = new Map(blocked.map((image) => [image.index, image]));
  for (const img of root.querySelectorAll('img')) {
    const index = imageIndex(img.getAttribute('src'));
    const image = index === undefined ? undefined : byIndex.get(index);
    if (image) img.replaceWith(note(img, image, load));
  }
}

function note(img: HTMLImageElement, image: BlockedImage, load: (index: number) => Promise<boolean>): HTMLElement {
  const box = document.createElement('span');
  box.className = 'image-held';
  held.set(box, image);
  const text = document.createElement('span');
  text.className = 'image-held-text';
  text.id = `image-held-${++ids}`;
  text.textContent = noteText(image);
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'image-load';
  button.textContent = t('imageLoadAnyway');
  button.setAttribute('aria-describedby', text.id);
  button.addEventListener('click', async () => {
    button.disabled = true;
    const loaded = await load(image.index).catch(() => false);
    if (loaded && box.isConnected) box.replaceWith(img);
    else button.disabled = false;
  });
  box.append(text, button);
  return box;
}

/** Says the notes under `root` again in the interface language. */
export function relabelImages(root: ParentNode): void {
  for (const box of root.querySelectorAll<HTMLElement>('.image-held')) {
    const image = held.get(box);
    if (!image) continue;
    const text = box.querySelector('.image-held-text');
    if (text) text.textContent = noteText(image);
    const button = box.querySelector('button');
    if (button) button.textContent = t('imageLoadAnyway');
  }
}
