// Diagram placeholders: drawing the frontend ones, applying what the backend
// sends for the others, and math. Every library is loaded on first use.

import { diagramErrorText, errorText, sizeText, t } from './i18n';
import './styles/diagrams.css';

export type Theme = 'light' | 'dark';

/** Draws `src` into `el`, which is in the page so that it can be measured. */
export type Renderer = (src: string, el: HTMLElement, theme: Theme) => Promise<void>;

/** As the backend sends it: a kind and its values, no sentences. */
export type DiagramError =
  | { type: 'missingTool'; tool: string }
  | { type: 'failed'; detail: string }
  | { type: 'exitCode'; code: number }
  | { type: 'tooLarge' }
  | { type: 'invalidSvg' }
  | { type: 'crashed' }
  | { type: 'refRefused'; path: string }
  | { type: 'tikzRefused'; token: string }
  | { type: 'timeout'; secs: number }
  | { type: 'consentRequired' };

type ShownError = Exclude<DiagramError, { type: 'consentRequired' }>;

/** The payload of the `diagram-ready` event. */
export interface BackendResult {
  /** The tab the backend drew it for. */
  tab?: number;
  version: number;
  id: string;
  svg?: string | null;
  error?: DiagramError | null;
}

/** What the boxes ask of the application. */
export const hooks: {
  /** The user let the TikZ of the page in `root` run, once or from now on. */
  onConsent?: (root: HTMLElement, always: boolean) => void;
  /** The user asked for the settings file. */
  onOpenSettings?: () => void;
  /** The user asked to draw `el`, a diagram of the page in `root` that waited for its size. */
  onDrawLarge?: (root: HTMLElement, el: HTMLElement) => void;
} = {};

export const loaders: Record<string, () => Promise<Renderer>> = {
  mermaid: async () => (await import('./renderers/mermaid')).default,
  vega: async () => (await import('./renderers/vega')).vega,
  'vega-lite': async () => (await import('./renderers/vega')).vegaLite,
  wavedrom: async () => (await import('./renderers/wavedrom')).default,
  dot: async () => (await import('./renderers/graphviz')).default,
  graphviz: async () => (await import('./renderers/graphviz')).default,
};

const NAMES: Record<string, string> = {
  mermaid: 'Mermaid',
  vega: 'Vega',
  'vega-lite': 'Vega-Lite',
  wavedrom: 'WaveDrom',
  dot: 'GraphViz',
  graphviz: 'GraphViz',
  plantuml: 'PlantUML',
  puml: 'PlantUML',
  d2: 'D2',
  tikz: 'TikZ',
  pikchr: 'Pikchr',
};

const nameOf = (el: HTMLElement) => NAMES[el.dataset.lang ?? ''] ?? el.dataset.lang ?? '';

/** What a diagram's box is called in the interface. */
export const diagramName = (el: HTMLElement) => t('diagramName', { name: nameOf(el) });

/** `el` holds its drawing: it can be enlarged (`ui/lightbox`), from the keyboard too. */
function setDone(el: HTMLElement): void {
  el.dataset.state = 'done';
  el.tabIndex = 0;
  el.setAttribute('role', 'group');
  el.setAttribute('aria-label', t('diagramEnlarge', { name: nameOf(el) }));
}

/** `el` no longer holds a drawing. */
function clearDone(el: HTMLElement): void {
  for (const name of ['tabindex', 'role', 'aria-label']) el.removeAttribute(name);
}

/** The error each box shows, kept to show it again in another language. */
const errors = new WeakMap<HTMLElement, ShownError>();

/** The source blocks, kept while a box shows something else. */
const sources = new WeakMap<HTMLElement, Element | null>();

function sourceOf(el: HTMLElement): Element | null {
  if (!sources.has(el)) sources.set(el, el.querySelector(':scope > pre.diagram-src'));
  return sources.get(el) ?? null;
}

function node<K extends keyof HTMLElementTagNameMap>(tag: K, className: string, text = ''): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  element.className = className;
  element.textContent = text;
  return element;
}

function button(className: string, text: string, onClick: () => void): HTMLButtonElement {
  const element = node('button', className, text);
  element.type = 'button';
  element.addEventListener('click', onClick);
  return element;
}

function sourceDetails(el: HTMLElement): HTMLElement {
  const details = node('details', 'diagram-source');
  details.append(node('summary', '', t('showSource')));
  const source = sourceOf(el);
  if (source) details.append(source);
  return details;
}

function waitingLabel(el: HTMLElement): HTMLElement {
  return node('div', 'diagram-pending', t('diagramDrawing', { name: nameOf(el) }));
}

function setPending(el: HTMLElement): void {
  sourceOf(el);
  clearDone(el);
  el.dataset.state = 'pending';
  el.replaceChildren(waitingLabel(el));
}

function showError(el: HTMLElement, error: ShownError): void {
  errors.set(el, error);
  const [title, body] = diagramErrorText(nameOf(el), error);

  const box = node('div', 'diagram-box diagram-problem');
  box.append(node('strong', 'diagram-title', title));
  if (body) box.append(node('p', 'diagram-message', body));
  if (error.type === 'missingTool') {
    box.append(button('diagram-link', t('openSettings'), () => hooks.onOpenSettings?.()));
  }
  box.append(sourceDetails(el));
  clearDone(el);
  el.dataset.state = 'error';
  el.replaceChildren(box);
}

// TikZ consent. One answer covers every TikZ box on the page; it is noted on
// the boxes, so a new page asks again (or the backend remembers).

function showSkipped(el: HTMLElement): void {
  const box = node('div', 'diagram-skipped');
  box.append(node('span', 'diagram-title', t('tikzSkipped')), sourceDetails(el));
  el.dataset.state = 'skipped';
  el.replaceChildren(box);
}

function answerConsent(root: HTMLElement, answer: 'allowed' | 'declined', always = false): void {
  for (const el of root.querySelectorAll<HTMLElement>('.diagram[data-lang="tikz"]')) {
    el.dataset.consent = answer;
    if (el.dataset.state !== 'consent') continue;
    if (answer === 'allowed') setPending(el);
    else showSkipped(el);
  }
  if (answer === 'allowed') hooks.onConsent?.(root, always);
}

/** Asks about the TikZ in `el`; `takeFocus` is off when only relabelling. */
function askConsent(root: HTMLElement, el: HTMLElement, takeFocus = true): void {
  // An answer already given settles a question that arrives after it, and a
  // late question never replaces a drawing.
  if (el.dataset.state !== 'pending') return;
  if (el.dataset.consent === 'allowed') return;
  if (el.dataset.consent === 'declined') return showSkipped(el);

  sourceOf(el);
  const box = node('div', 'diagram-box diagram-consent');
  // What paper says in its place.
  box.dataset.printNote = t('tikzNotRun');
  const no = button('diagram-no', t('tikzNo'), () => answerConsent(root, 'declined'));
  box.append(
    node('p', 'diagram-message', t('tikzQuestion')),
    button('diagram-once', t('tikzOnce'), () => answerConsent(root, 'allowed', false)),
    button('diagram-always', t('tikzAlways'), () => answerConsent(root, 'allowed', true)),
    no,
  );
  el.dataset.state = 'consent';
  el.replaceChildren(box);
  // Only one box can hold the focus; a later one does not take it.
  if (takeFocus && !root.querySelector('.diagram-consent :focus')) no.focus({ preventScroll: true });
}

// Large diagrams wait until the user asks: drawing one can hold up the
// window, and nothing can stop a drawing once it started.

/** The size of each waiting box's source, kept to say it again in another language. */
const largeSizes = new WeakMap<HTMLElement, number>();
let largeIds = 0;

/** The size of `text` in UTF-8, as the backend counts it. */
export function utf8Length(text: string): number {
  return new TextEncoder().encode(text).length;
}

/** Asks before drawing `el`, whose source is `bytes` long. */
function askLarge(root: HTMLElement, el: HTMLElement, bytes: number): void {
  sourceOf(el);
  largeSizes.set(el, bytes);
  const size = sizeText(bytes, 'KB');
  const box = node('div', 'diagram-box diagram-large');
  // What paper says in its place.
  box.dataset.printNote = t('diagramLargeNotDrawn', { size });
  const message = node('p', 'diagram-message', t('diagramLarge', { size }));
  message.id = `diagram-large-${++largeIds}`;
  const draw = button('diagram-draw', t('diagramDrawAnyway'), () => hooks.onDrawLarge?.(root, el));
  draw.setAttribute('aria-describedby', message.id);
  box.append(message, draw);
  el.dataset.state = 'large';
  el.replaceChildren(box);
}

/**
 * The user asked to draw `el`, which waited for its size: a frontend diagram
 * is drawn here, a backend one waits for its result like any other.
 */
export async function drawLargeDiagram(el: HTMLElement, theme: Theme, l: typeof loaders = loaders): Promise<void> {
  if (el.dataset.state !== 'large') return;
  // Should drawing it fail, the box must not ask again.
  el.dataset.released = '';
  setPending(el);
  if (!isFrontend(el, l)) return;
  ours.add(el);
  await draw(el, theme, l[el.dataset.lang ?? '']);
}

// Frontend diagrams.

/**
 * The boxes this page chose to draw: within the size limit, or asked for by the
 * user. Only these are drawn again in another theme. Raw HTML can fake a box
 * in any state, and one that was never waiting was never measured.
 */
const ours = new WeakSet<HTMLElement>();

/** The newest drawing of each box; an older one that finishes late is dropped. */
const drawn = new WeakMap<HTMLElement, number>();

async function draw(el: HTMLElement, theme: Theme, load: () => Promise<Renderer>): Promise<void> {
  const turn = (drawn.get(el) ?? 0) + 1;
  drawn.set(el, turn);
  const source = sourceOf(el)?.textContent ?? '';
  const output = node('div', 'diagram-output');
  // The label stays until the drawing is complete.
  el.append(output);
  try {
    const render = await load();
    await render(source, output, theme);
    if (drawn.get(el) !== turn) return;
    el.replaceChildren(output);
    setDone(el);
  } catch (error) {
    if (drawn.get(el) !== turn) return;
    showError(el, { type: 'failed', detail: errorText(error) });
  }
}

/** Whether `el` is drawn here, by one of `l`, and not by the backend. */
function isFrontend(el: HTMLElement, l: typeof loaders): boolean {
  return el.dataset.id === undefined && Object.prototype.hasOwnProperty.call(l, el.dataset.lang ?? '');
}

/**
 * Labels every waiting placeholder under `root` and draws those of the frontend
 * languages. The backend's stay waiting for `applyBackendResult`. A diagram
 * whose source is longer than `limit` bytes (the backend's, from the page it
 * sent) asks first; the backend marks its own such boxes with `data-large`.
 */
export async function renderFrontendDiagrams(
  root: HTMLElement,
  theme: Theme,
  l: typeof loaders = loaders,
  limit = Infinity,
): Promise<void> {
  const drawings: Promise<void>[] = [];
  for (const el of root.querySelectorAll<HTMLElement>('.diagram[data-state="pending"]')) {
    if (el.dataset.id !== undefined) {
      const large = Number(el.dataset.large);
      if (el.dataset.large !== undefined && large > 0) askLarge(root, el, large);
      else setPending(el);
      continue;
    }
    if (!isFrontend(el, l)) {
      setPending(el);
      continue;
    }
    // Measured here, not taken from the page: raw HTML can fake a box.
    const bytes = utf8Length(sourceOf(el)?.textContent ?? '');
    if (bytes > limit) {
      askLarge(root, el, bytes);
      continue;
    }
    setPending(el);
    ours.add(el);
    drawings.push(draw(el, theme, l[el.dataset.lang ?? '']));
  }
  await Promise.all(drawings);
}

/** Draws the frontend diagrams this page drew again, from their kept source, in `theme`. */
export async function redrawFrontendDiagrams(root: HTMLElement, theme: Theme, l: typeof loaders = loaders): Promise<void> {
  const drawings: Promise<void>[] = [];
  for (const el of root.querySelectorAll<HTMLElement>('.diagram[data-state]')) {
    // One still waiting for the user stays so.
    if (!ours.has(el) || !isFrontend(el, l) || el.dataset.state === 'large') continue;
    // Keeps the page from jumping while the box only holds its label.
    el.style.minHeight = `${el.offsetHeight}px`;
    setPending(el);
    drawings.push(draw(el, theme, l[el.dataset.lang ?? '']).then(() => void (el.style.minHeight = '')));
  }
  await Promise.all(drawings);
}

// Backend diagrams.

/** Returns false if the result is for another version or no box has its id. */
export function applyBackendResult(root: HTMLElement, currentVersion: number, msg: BackendResult): boolean {
  if (msg.version !== currentVersion) return false;
  // Raw HTML in the document can fake a box with the same id, so all get it.
  const targets = [...root.querySelectorAll<HTMLElement>('.diagram[data-id]')].filter((el) => el.dataset.id === msg.id);
  for (const el of targets) {
    if (msg.error?.type === 'consentRequired') {
      askConsent(root, el);
    } else if (msg.error) {
      sourceOf(el);
      showError(el, msg.error);
    } else {
      sourceOf(el);
      // Sanitized by the backend.
      el.innerHTML = msg.svg ?? '';
      setDone(el);
    }
  }
  return targets.length > 0;
}

/** Keeps a result whose page is not shown yet in its tab's `buffer`; see `flushBuffered`. */
export function bufferBackendResult(buffer: BackendResult[], msg: BackendResult): void {
  buffer.push(msg);
}

/**
 * Call once the page of `currentVersion` is in `root`: applies the results held
 * for it in `buffer`, keeps the newer ones and drops the older ones. Each tab
 * has its own buffer, so one tab's page never drops another's results.
 */
export function flushBuffered(root: HTMLElement, currentVersion: number, buffer: BackendResult[]): void {
  const due = buffer.filter((msg) => msg.version === currentVersion);
  const kept = buffer.filter((msg) => msg.version > currentVersion);
  buffer.splice(0, Infinity, ...kept);
  for (const msg of due) applyBackendResult(root, currentVersion, msg);
}

/**
 * Puts the boxes under `root` into the interface language again: what they say
 * while waiting, failed, skipped or asking, and the names of the drawn ones.
 * Drawings are not touched.
 */
export function relabelDiagrams(root: HTMLElement): void {
  for (const el of root.querySelectorAll<HTMLElement>('.diagram[data-state]')) {
    const state = el.dataset.state;
    if (state === 'pending') {
      const label = el.querySelector(':scope > .diagram-pending');
      if (label) label.textContent = t('diagramDrawing', { name: nameOf(el) });
    } else if (state === 'done') {
      // Not one the document's own HTML made up.
      if (el.hasAttribute('tabindex')) setDone(el);
    } else if (state === 'error') {
      const error = errors.get(el);
      if (error) showError(el, error);
    } else if (state === 'skipped') {
      showSkipped(el);
    } else if (state === 'large') {
      const hadFocus = el.contains(document.activeElement);
      askLarge(root, el, largeSizes.get(el) ?? 0);
      if (hadFocus) el.querySelector('button')?.focus({ preventScroll: true });
    } else if (state === 'consent') {
      // The answer that had the focus keeps it; nothing else takes it.
      const focused = [...el.querySelectorAll('button')].indexOf(document.activeElement as HTMLButtonElement);
      el.dataset.state = 'pending';
      askConsent(root, el, false);
      if (focused >= 0) el.querySelectorAll('button')[focused]?.focus({ preventScroll: true });
    }
  }
}

/** Draws the math comrak marked with `data-math-style`. */
export async function renderMath(root: HTMLElement): Promise<void> {
  const marked = root.querySelectorAll<HTMLElement>('[data-math-style]');
  if (marked.length === 0) return;
  const { default: render } = await import('./renderers/math');
  for (const el of marked) render(el);
}

export function pendingCount(root: HTMLElement): number {
  return root.querySelectorAll('.diagram[data-state="pending"]').length;
}
