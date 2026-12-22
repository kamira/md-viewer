// A diagram or image on its own over the whole window, to zoom and move about in.

import { diagramName } from '../diagrams';
import { t } from '../i18n';
import { closeDialog, showModal } from './dialogs';
import type { Shell } from './shell';

interface Size {
  width: number;
  height: number;
}

interface Point {
  x: number;
  y: number;
}

/** Where the drawing's top left corner is in the stage, and how much it is enlarged. */
export interface View extends Point {
  scale: number;
}

/** Between the fitted drawing and the edges of the window. */
const MARGIN = 24;
/** Above it there is also the bar with the buttons. */
const TOP = 64;
const MIN_SCALE = 0.2;
const MAX_SCALE = 16;
/** One press of a button or key. */
const STEP = 1.25;
/** One press of an arrow key, in pixels. */
const MOVE = 60;
/** What stays in the window of a drawing moved to its edge. */
const IN_SIGHT = 48;
/** A pointer that moved further than this dragged; it did not click. */
const DRAG = 4;

const clamp = (n: number, min: number, max: number) => Math.min(Math.max(n, min), max);

/** The whole drawing, as large as the window allows, centred under the bar. */
export function fitView(size: Size, stage: Size): View {
  const width = stage.width - 2 * MARGIN;
  const height = stage.height - TOP - MARGIN;
  const room = Math.min(width / size.width, height / size.height);
  const scale = room > 0 ? room : 1;
  return { scale, x: MARGIN + (width - size.width * scale) / 2, y: TOP + (height - size.height * scale) / 2 };
}

/** `view` at `scale`, with what is at `point` staying there. */
export function zoomAt(view: View, scale: number, point: Point): View {
  const ratio = scale / view.scale;
  return { scale, x: point.x - (point.x - view.x) * ratio, y: point.y - (point.y - view.y) * ratio };
}

/** `view`, moved back as far as needed for some of the drawing to show. */
export function keepInSight(view: View, size: Size, stage: Size): View {
  const along = (at: number, length: number, room: number) => {
    const least = Math.min(IN_SIGHT, length, room);
    return clamp(at, least - length, room - least);
  };
  return {
    scale: view.scale,
    x: along(view.x, size.width * view.scale, stage.width),
    y: along(view.y, size.height * view.scale, stage.height),
  };
}

/** The drawing in a diagram's box; WaveDrom's is in a shadow root. */
function drawingOf(box: HTMLElement): SVGSVGElement | null {
  const svg = box.querySelector('svg');
  if (svg) return svg;
  for (const el of box.querySelectorAll('*')) {
    const inside = el.shadowRoot?.querySelector('svg');
    if (inside) return inside;
  }
  return null;
}

/** The drawing's own size, whatever the page made of it. */
function sizeOf(svg: SVGSVGElement): Size {
  const [, , width, height] = (svg.getAttribute('viewBox') ?? '').trim().split(/[\s,]+/).map(Number);
  if (width > 0 && height > 0) return { width, height };
  const shown = svg.getBoundingClientRect();
  return { width: shown.width || 300, height: shown.height || 150 };
}

/** What has a use of its own when clicked: links, and the controls of a Vega chart. */
const CONTROLS = 'a, button, input, select, textarea, label, summary';

/** An image of the document that is loaded, and not (in) a link. */
const enlargeable = (el: Element): el is HTMLImageElement =>
  el instanceof HTMLImageElement && el.naturalWidth > 0 && !el.closest(CONTROLS);

/** Opens a drawn diagram or an image when it is clicked, or on Enter while it has the focus. */
export function installLightbox(shell: Shell): void {
  // Once loaded, an image can be reached from the keyboard. `load` does not bubble.
  shell.content.addEventListener(
    'load',
    (event) => {
      if (event.target instanceof Element && enlargeable(event.target)) event.target.tabIndex = 0;
    },
    true,
  );
  let pressed: Point | undefined;
  shell.content.addEventListener(
    'pointerdown',
    (event) => (pressed = { x: event.clientX, y: event.clientY }),
    true,
  );
  shell.content.addEventListener('click', (event) => {
    const from = pressed;
    pressed = undefined;
    // Selecting text or dragging in a chart is not a click on the diagram.
    if (from && Math.hypot(event.clientX - from.x, event.clientY - from.y) > DRAG) return;
    for (const target of event.composedPath()) {
      if (!(target instanceof Element)) continue;
      if (target.matches(CONTROLS) || target === shell.content) return;
      if (enlargeable(target)) return openImage(shell, target);
      if (target instanceof HTMLElement && target.matches('.diagram')) return openDiagram(shell, target);
    }
  });
  shell.content.addEventListener('keydown', (event) => {
    const target = event.target;
    if (event.key !== 'Enter' || event.repeat || event.ctrlKey || event.altKey || event.metaKey) return;
    if (!(target instanceof HTMLElement)) return;
    const image = enlargeable(target);
    if (!image && !target.matches('.diagram[data-state="done"]')) return;
    event.preventDefault();
    if (image) openImage(shell, target);
    else openDiagram(shell, target);
  });
}

/** Closes the lightbox, if it is open. */
export function closeLightbox(shell: Shell): void {
  const dialog = shell.root.querySelector<HTMLDialogElement>('.lightbox');
  if (dialog) closeDialog(dialog);
}

function openDiagram(shell: Shell, box: HTMLElement): void {
  const svg = box.dataset.state === 'done' ? drawingOf(box) : null;
  if (!svg) return;
  open(shell, svg, svg.cloneNode(true) as SVGSVGElement, sizeOf(svg), diagramName(box));
}

function openImage(shell: Shell, img: HTMLImageElement): void {
  const copy = document.createElement('img');
  copy.src = img.currentSrc || img.src;
  copy.alt = img.alt;
  const size = { width: img.naturalWidth, height: img.naturalHeight };
  open(shell, img, copy, size, img.alt || t('image'));
}

/** Shows `copy`, of `original` in the page, at `size` for 100%. */
function open(
  shell: Shell,
  original: Element,
  copy: SVGSVGElement | HTMLImageElement,
  size: Size,
  name: string,
): void {
  const host = document.createElement('div');
  host.className = 'lightbox-drawing';
  // The text was measured in the page's font.
  const page = getComputedStyle(original.parentElement ?? original);
  host.style.font = page.font;
  host.style.color = page.color;
  copy.style.display = 'block';
  copy.style.width = `${size.width}px`;
  copy.style.height = `${size.height}px`;
  copy.style.maxWidth = copy.style.maxHeight = 'none';
  // A shadow root keeps the copy's ids and styles apart from the page's.
  host.attachShadow({ mode: 'open' }).append(copy);

  const stage = document.createElement('div');
  stage.className = 'lightbox-stage';
  stage.tabIndex = 0;
  stage.setAttribute('role', 'group');
  stage.setAttribute('aria-label', name);
  stage.append(host);

  const button = (className: string, text: string, label: string, onClick: () => void) => {
    const el = document.createElement('button');
    el.type = 'button';
    el.className = className;
    el.textContent = text;
    el.title = label;
    el.setAttribute('aria-label', label);
    el.addEventListener('click', onClick);
    return el;
  };
  const percent = document.createElement('output');
  percent.className = 'lightbox-scale';
  const bar = document.createElement('div');
  bar.className = 'lightbox-bar';
  bar.append(
    button('lightbox-out', '−', t('zoomOut'), () => zoom(1 / STEP)),
    percent,
    button('lightbox-in', '+', t('zoomIn'), () => zoom(STEP)),
    button('lightbox-fit', t('zoomFit'), t('zoomFitTitle'), () => fit()),
    button('lightbox-close', '✕', t('close'), () => closeDialog(dialog)),
  );

  const dialog = document.createElement('dialog');
  dialog.className = 'app-dialog lightbox';
  dialog.setAttribute('aria-label', name);
  dialog.append(stage, bar);

  // The view.

  let view: View;
  /** Follows the window's size until the user zooms or moves. */
  let fitted = true;
  const room = (): Size => ({ width: stage.clientWidth, height: stage.clientHeight });
  const show = (next: View) => {
    view = next;
    host.style.transform = `translate(${view.x}px, ${view.y}px) scale(${view.scale})`;
    percent.textContent = `${Math.round(view.scale * 100)}%`;
  };
  const fit = () => {
    fitted = true;
    show(fitView(size, room()));
  };
  const change = (next: View) => {
    fitted = false;
    show(keepInSight(next, size, room()));
  };
  const move = (x: number, y: number) => change({ scale: view.scale, x: view.x + x, y: view.y + y });
  /** Zooms about `point`, or the middle of the window. */
  const zoom = (factor: number, point?: Point) => {
    const { width, height } = room();
    // A huge or tiny drawing may fit only outside the usual range.
    const fit = fitView(size, { width, height }).scale;
    const scale = clamp(view.scale * factor, Math.min(MIN_SCALE, fit), Math.max(MAX_SCALE, fit));
    change(zoomAt(view, scale, point ?? { x: width / 2, y: height / 2 }));
  };
  const inStage = (event: MouseEvent): Point => {
    const { left, top } = stage.getBoundingClientRect();
    return { x: event.clientX - left, y: event.clientY - top };
  };

  // The wheel and the keys.

  stage.addEventListener(
    'wheel',
    (event) => {
      event.preventDefault();
      // Lines or pages, from some mice, count as pixels.
      const delta = event.deltaY * (event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? 400 : 1);
      // A touchpad's pinch comes as small steps with Ctrl.
      zoom(Math.exp(-clamp(delta, -200, 200) * (event.ctrlKey ? 0.01 : 0.002)), inStage(event));
    },
    { passive: false },
  );
  const keys: Record<string, () => void> = {
    '+': () => zoom(STEP),
    '=': () => zoom(STEP),
    '-': () => zoom(1 / STEP),
    '0': fit,
    ArrowLeft: () => move(MOVE, 0),
    ArrowRight: () => move(-MOVE, 0),
    ArrowUp: () => move(0, MOVE),
    ArrowDown: () => move(0, -MOVE),
  };
  dialog.addEventListener('keydown', (event) => {
    if (event.ctrlKey || event.altKey || event.metaKey || !Object.prototype.hasOwnProperty.call(keys, event.key)) return;
    event.preventDefault();
    keys[event.key]();
  });

  // Dragging with one pointer; two fingers also zoom.

  const pointers = new Map<number, Point>();
  let start: Point = { x: 0, y: 0 };
  let dragging = false;
  stage.addEventListener('pointerdown', (event) => {
    if (event.button !== 0) return;
    pointers.set(event.pointerId, inStage(event));
    if (pointers.size === 1) {
      start = inStage(event);
      dragging = false;
    }
  });
  stage.addEventListener('pointermove', (event) => {
    const before = pointers.get(event.pointerId);
    if (!before) return;
    const now = inStage(event);
    if (!dragging) {
      if (pointers.size === 1 && Math.hypot(now.x - start.x, now.y - start.y) <= DRAG) return;
      dragging = true;
      stage.classList.add('dragging');
    }
    // Only now: a link would not get the click of a pointer held from the start.
    stage.setPointerCapture?.(event.pointerId);
    pointers.set(event.pointerId, now);
    const other = [...pointers].find(([id]) => id !== event.pointerId)?.[1];
    if (!other) return move(now.x - before.x, now.y - before.y);
    const distance = (point: Point) => Math.max(1, Math.hypot(point.x - other.x, point.y - other.y));
    // What was halfway between the fingers stays there.
    const middle = (point: Point) => ({ x: (point.x + other.x) / 2, y: (point.y + other.y) / 2 });
    move(middle(now).x - middle(before).x, middle(now).y - middle(before).y);
    zoom(distance(now) / distance(before), middle(now));
  });
  const release = (event: PointerEvent) => {
    pointers.delete(event.pointerId);
    if (pointers.size === 0) stage.classList.remove('dragging');
  };
  stage.addEventListener('pointerup', release);
  stage.addEventListener('pointercancel', release);
  // The browser's own dragging of a link would end ours.
  stage.addEventListener('dragstart', (event) => event.preventDefault());
  // A link followed leads elsewhere; the window's link handler does the rest.
  stage.addEventListener('click', (event) => {
    if (event.composedPath().some((el) => el instanceof Element && el.localName === 'a')) closeDialog(dialog);
  });

  const resized = () => (fitted ? fit() : show(keepInSight(view, size, room())));
  window.addEventListener('resize', resized);
  dialog.addEventListener('close', () => window.removeEventListener('resize', resized));

  showModal(shell, dialog, stage);
  fit();
}
