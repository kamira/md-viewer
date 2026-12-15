// Diagram placeholders: drawing the frontend ones, applying what the backend
// sends for the others, and math. Every library is loaded on first use.

import './styles/diagrams.css';

export type Theme = 'light' | 'dark';

/** Draws `src` into `el`, which is in the page so that it can be measured. */
export type Renderer = (src: string, el: HTMLElement, theme: Theme) => Promise<void>;

export type DiagramError =
  | { type: 'missingTool'; tool: string; hint: string }
  | { type: 'failed'; message: string }
  | { type: 'timeout'; secs: number }
  | { type: 'consentRequired' };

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

const CONSENT_QUESTION = '這份文件含 TikZ。編譯時會執行 TeX，可能讀取檔案或網路路徑。要執行嗎？';

const nameOf = (el: HTMLElement) => NAMES[el.dataset.lang ?? ''] ?? el.dataset.lang ?? '';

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
  details.append(node('summary', '', '顯示原始碼'));
  const source = sourceOf(el);
  if (source) details.append(source);
  return details;
}

function waitingLabel(el: HTMLElement): HTMLElement {
  return node('div', 'diagram-pending', `${nameOf(el)} 圖繪製中…`);
}

function setPending(el: HTMLElement): void {
  sourceOf(el);
  el.dataset.state = 'pending';
  el.replaceChildren(waitingLabel(el));
}

function showError(el: HTMLElement, error: Exclude<DiagramError, { type: 'consentRequired' }>): void {
  const name = nameOf(el);
  const [title, body] =
    error.type === 'missingTool'
      ? [`${name} 圖無法顯示：找不到 ${error.tool}`, error.hint]
      : error.type === 'timeout'
        ? [`${name} 圖繪製逾時（${error.secs} 秒）`, '']
        : [`${name} 圖繪製失敗`, error.message];

  const box = node('div', 'diagram-box diagram-problem');
  box.append(node('strong', 'diagram-title', title));
  if (body) box.append(node('p', 'diagram-message', body));
  if (error.type === 'missingTool') {
    box.append(button('diagram-link', '開啟設定檔', () => hooks.onOpenSettings?.()));
  }
  box.append(sourceDetails(el));
  el.dataset.state = 'error';
  el.replaceChildren(box);
}

// TikZ consent. One answer covers every TikZ box on the page; it is noted on
// the boxes, so a new page asks again (or the backend remembers).

function showSkipped(el: HTMLElement): void {
  const box = node('div', 'diagram-skipped');
  box.append(node('span', 'diagram-title', '已略過 TikZ 圖'), sourceDetails(el));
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

function askConsent(root: HTMLElement, el: HTMLElement): void {
  // An answer already given settles a question that arrives after it, and a
  // late question never replaces a drawing.
  if (el.dataset.state !== 'pending') return;
  if (el.dataset.consent === 'allowed') return;
  if (el.dataset.consent === 'declined') return showSkipped(el);

  sourceOf(el);
  const box = node('div', 'diagram-box diagram-consent');
  const no = button('diagram-no', '不要', () => answerConsent(root, 'declined'));
  box.append(
    node('p', 'diagram-message', CONSENT_QUESTION),
    button('diagram-once', '執行一次', () => answerConsent(root, 'allowed', false)),
    button('diagram-always', '這份文件一律允許', () => answerConsent(root, 'allowed', true)),
    no,
  );
  el.dataset.state = 'consent';
  el.replaceChildren(box);
  // Only one box can hold the focus; a later one does not take it.
  if (!root.querySelector('.diagram-consent :focus')) no.focus({ preventScroll: true });
}

// Frontend diagrams.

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
    el.dataset.state = 'done';
  } catch (error) {
    if (drawn.get(el) !== turn) return;
    showError(el, { type: 'failed', message: error instanceof Error ? error.message : String(error) });
  }
}

/** Whether `el` is drawn here, by one of `l`, and not by the backend. */
function isFrontend(el: HTMLElement, l: typeof loaders): boolean {
  return el.dataset.id === undefined && Object.prototype.hasOwnProperty.call(l, el.dataset.lang ?? '');
}

/**
 * Labels every waiting placeholder under `root` and draws those of the frontend
 * languages. The backend's stay waiting for `applyBackendResult`.
 */
export async function renderFrontendDiagrams(root: HTMLElement, theme: Theme, l: typeof loaders = loaders): Promise<void> {
  const drawings: Promise<void>[] = [];
  for (const el of root.querySelectorAll<HTMLElement>('.diagram[data-state="pending"]')) {
    setPending(el);
    if (isFrontend(el, l)) drawings.push(draw(el, theme, l[el.dataset.lang ?? '']));
  }
  await Promise.all(drawings);
}

/** Draws the frontend diagrams again, from their kept source, in `theme`. */
export async function redrawFrontendDiagrams(root: HTMLElement, theme: Theme, l: typeof loaders = loaders): Promise<void> {
  const drawings: Promise<void>[] = [];
  for (const el of root.querySelectorAll<HTMLElement>('.diagram[data-state]')) {
    if (!isFrontend(el, l)) continue;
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
      el.dataset.state = 'done';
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
