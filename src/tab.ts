// One tab: one document, its page, contents, section history and loading.
// The window around it is reached through `TabHost`.

import type { InvokeArgs } from '@tauri-apps/api/core';
import {
  applyBackendResult,
  bufferBackendResult,
  drawLargeDiagram,
  flushBuffered,
  redrawFrontendDiagrams,
  relabelDiagrams,
  renderFrontendDiagrams,
  renderMath,
  type BackendResult,
  type Theme,
} from './diagrams';
import { errorText, t } from './i18n';
import { holdBackImages, relabelImages, type BlockedImage } from './images';
import type { TooComplex } from './ui/dialogs';
import { fileName, History, type Entry } from './nav';
import {
  activeHeadingId,
  buildToc,
  jumpHolds,
  relabelToc,
  showActiveHeading,
  type Jump,
  type TocEntry,
} from './ui/toc';

/** What `open_document` returns. */
export interface DocumentPayload {
  path: string;
  title: string;
  html: string;
  toc: TocEntry[];
  version: number;
  frontendDiagrams: number;
  backendDiagrams: number;
  wordCount: number;
  /** The images shown as a note until the user asks for them. */
  blockedImages?: BlockedImage[];
  /** The page is the document's text as it is: it nests too deeply to render. */
  plain?: boolean;
  /** The largest diagram source drawn without asking, in bytes. */
  diagramLimit?: number;
}

/** What a tab needs from the window. */
export interface TabHost {
  invoke<T>(command: string, args?: InvokeArgs): Promise<T>;
  isCurrent(tab: Tab): boolean;
  /** Something of the tab the window shows changed: title, arrows, status, buttons. */
  changed(tab: Tab): void;
  theme(): Theme;
  now(): Date;
  toast(message: string): void;
  /** The tab's first document could not be shown: it has nothing to show. */
  failed(tab: Tab): void;
  /** The document is too complex to render: true to show its text, false to leave it. */
  askTooComplex(tab: Tab, problem: TooComplex): Promise<boolean>;
}

/** Where on a page to be: at a heading, or else at a scroll position. */
type Place = Entry;

/** A read of the tab's file, asked for and not shown yet. */
interface Request {
  path: string;
  place: Place;
  /** `open` starts the tab's history, the others read the same document again. */
  kind: 'open' | 'reload' | 'changed';
  /** The document's text as it is, not rendered. */
  plain?: boolean;
}

/** What a backend `tooDeep` or `tooLarge` failure says. */
function tooComplex(error: unknown): TooComplex | undefined {
  if (typeof error !== 'object' || error === null) return undefined;
  const { code, depth, elements } = error as { code?: unknown; depth?: unknown; elements?: unknown };
  if (code === 'tooDeep' && typeof depth === 'number') return { kind: 'deep', depth };
  if (code === 'tooLarge' && typeof elements === 'number') return { kind: 'large', elements };
  return undefined;
}

/** What the status bar says for a tab, kept as data so it can be said in another language. */
export interface Status {
  refresh?: { kind: 'refreshed'; time: string } | { kind: 'revealed'; name: string };
  diagrams?: { done: number; total: number };
  words?: number;
}

/** The status bar's three texts, in the interface language. */
export function statusText(status: Status | undefined): { refresh: string; diagrams: string; words: string } {
  const { refresh, diagrams, words } = status ?? {};
  return {
    refresh:
      refresh?.kind === 'refreshed'
        ? t('refreshedAt', { time: refresh.time })
        : refresh?.kind === 'revealed'
          ? t('revealed', { name: refresh.name })
          : '',
    diagrams: diagrams ? t('diagramsDone', diagrams) : '',
    words: words === undefined ? '' : t('words', { n: words.toLocaleString() }),
  };
}

const node = <K extends keyof HTMLElementTagNameMap>(tag: K, className: string): HTMLElementTagNameMap[K] => {
  const el = document.createElement(tag);
  el.className = className;
  return el;
};

export class Tab {
  /** The tab in the tab row: the tab itself and its ✕ beside it. */
  readonly button: HTMLElement;
  /** The part with `role="tab"`; the ✕ stays outside it, or assistive technology could not reach it. */
  private readonly handle: HTMLElement;
  /** The part that scrolls. */
  readonly scroller: HTMLElement;
  /** Holds the rendered page, and nothing of the application's. */
  readonly page: HTMLElement;
  /** The contents list. */
  readonly toc: HTMLElement;
  readonly status: Status = {};
  doc?: DocumentPayload;
  private readonly label: HTMLElement;
  private readonly close: HTMLButtonElement;
  private history = new History();
  private request?: Request;
  /** Only the newest request may change the page. */
  private latest = 0;
  /** The read the question on screen, or waiting for its turn, now answers. */
  private question?: { request: Request; id: number };
  /** The page on screen changed while another read was on its way. */
  private stale = false;
  /** A read was given up on, which the backend may still have carried out. */
  private overtaken = false;
  /** Where to be while the page is still growing, and where that put us. */
  private settling?: { place: Place; at: number };
  /** The heading last jumped to, until the reader scrolls. */
  private jump?: Jump;
  /** Results of the backend that came before their page. */
  private early: BackendResult[] = [];
  /** A page that arrived while the tab was hidden, shown when it is shown. */
  private arrived?: { payload: DocumentPayload; request: Request };
  /** The file changed while the tab was hidden. */
  private changedWhileHidden = false;
  /** The theme its diagrams were drawn in. */
  private drawnTheme?: Theme;
  /** The scroll position while hidden. */
  private keptScroll = 0;
  private closed = false;

  constructor(
    readonly id: number,
    /** The file asked for; the backend's absolute path once shown. */
    public path: string,
    private host: TabHost,
    onSelect: () => void,
    onClose: () => void,
  ) {
    this.button = node('div', 'tab');
    this.button.setAttribute('role', 'presentation');
    this.handle = node('div', 'tab-handle');
    this.handle.setAttribute('role', 'tab');
    this.handle.id = `tab-${id}`;
    this.handle.setAttribute('aria-controls', `page-${id}`);
    this.handle.setAttribute('aria-selected', 'false');
    this.handle.tabIndex = -1;
    this.label = node('span', 'tab-title');
    const spinner = node('span', 'tab-spinner');
    spinner.setAttribute('aria-hidden', 'true');
    this.handle.append(spinner, this.label);
    this.close = node('button', 'tab-close');
    this.close.type = 'button';
    this.close.textContent = '✕';
    this.close.tabIndex = -1;
    this.button.append(this.handle, this.close);
    this.close.addEventListener('click', (event) => {
      event.stopPropagation();
      onClose();
    });
    this.handle.addEventListener('click', onSelect);
    // A middle click would start the webview's autoscroll.
    this.button.addEventListener('mousedown', (event) => {
      if (event.button === 1) event.preventDefault();
    });
    this.button.addEventListener('auxclick', (event) => {
      if (event.button === 1) onClose();
    });
    this.handle.addEventListener('keydown', (event) => {
      if (event.key === 'Enter' || event.key === ' ') {
        event.preventDefault();
        onSelect();
      }
    });

    this.scroller = node('div', 'page');
    this.scroller.id = `page-${id}`;
    this.scroller.setAttribute('role', 'tabpanel');
    this.scroller.setAttribute('aria-labelledby', this.handle.id);
    this.page = node('article', 'markdown-body');
    this.scroller.append(this.page);
    this.toc = node('nav', 'toc-list');
    this.scroller.hidden = this.toc.hidden = true;
    this.scroller.addEventListener('scroll', () => this.highlightHeading(), { passive: true });
    // Diagrams change state on their own schedule.
    new MutationObserver(() => {
      this.countDiagrams();
      this.settle();
    }).observe(this.page, { subtree: true, childList: true, attributeFilter: ['data-state'] });
    this.paintButton();
  }

  get title(): string {
    return this.doc?.title ?? fileName(this.path);
  }

  get loading(): boolean {
    return this.request !== undefined;
  }

  // Showing the tab.

  show(): void {
    this.scroller.hidden = this.toc.hidden = false;
    this.scroller.scrollTop = this.keptScroll;
    this.handle.setAttribute('aria-selected', 'true');
    this.handle.tabIndex = 0;
    this.button.classList.add('current');
    this.button.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
    const arrived = this.arrived;
    this.arrived = undefined;
    if (arrived) void this.render(arrived.payload, arrived.request);
    else this.redraw();
    if (this.changedWhileHidden) {
      this.changedWhileHidden = false;
      this.onDocumentChanged();
    }
  }

  /** Puts the keyboard on the tab in the tab row. */
  focus(): void {
    this.handle.focus();
  }

  hide(): void {
    this.keptScroll = this.scroller.scrollTop;
    this.scroller.hidden = this.toc.hidden = true;
    this.handle.setAttribute('aria-selected', 'false');
    this.handle.tabIndex = -1;
    this.button.classList.remove('current');
  }

  /** Takes the tab out of the window and tells the backend to forget it. */
  dispose(): void {
    this.closed = true;
    this.request = undefined;
    this.button.remove();
    this.scroller.remove();
    this.toc.remove();
    void this.host.invoke('close_tab', { tab: this.id }).catch(() => {});
  }

  /** Says everything of the tab again in the interface language; the document stays as it is. */
  relabel(): void {
    this.paintButton();
    relabelToc(this.toc);
    relabelDiagrams(this.page);
    relabelImages(this.page);
  }

  /** Draws the diagrams again if the theme changed since they were drawn. */
  redraw(): void {
    const theme = this.host.theme();
    if (!this.doc || this.drawnTheme === theme) return;
    this.drawnTheme = theme;
    void this.attempt(redrawFrontendDiagrams(this.page, theme));
  }

  // Reading the document.

  open(fragment?: string): Promise<void> {
    return this.load({ path: this.path, place: { fragment, scrollY: 0 }, kind: 'open' });
  }

  reload(): Promise<void> {
    if (!this.doc) return Promise.resolve();
    return this.load(this.request ?? { path: this.doc.path, place: { scrollY: 0 }, kind: 'reload', plain: this.doc.plain });
  }

  /** The tab's file changed on disk. */
  onDocumentChanged(): void {
    if (this.closed) return;
    if (this.request) {
      // Read it again: what is on the way may be the old content.
      void this.load(this.request);
    } else if (!this.host.isCurrent(this)) {
      // Also a first page that arrived while hidden: it is out of date already.
      if (this.doc || this.arrived) this.changedWhileHidden = true;
    } else if (this.doc) {
      void this.load({ path: this.doc.path, place: { scrollY: 0 }, kind: 'changed', plain: this.doc.plain });
    }
  }

  private async load(request: Request): Promise<void> {
    const id = ++this.latest;
    if (this.request) this.overtaken = true;
    this.request = request;
    this.paintButton();
    let payload: DocumentPayload;
    try {
      const args = { tab: this.id, path: request.path, ...(request.plain ? { plain: true } : {}) };
      payload = await this.host.invoke<DocumentPayload>('open_document', args);
    } catch (error) {
      if (id !== this.latest || this.closed) return;
      const problem = tooComplex(error);
      if (problem !== undefined && !request.plain) void this.tooComplex(request, problem, id);
      else this.failed(request, error);
      return;
    }
    if (this.closed || id !== this.latest || (this.doc && payload.version < this.doc.version)) return;
    this.request = undefined;
    this.stale = this.overtaken = false;
    this.paintButton();
    if (this.host.isCurrent(this)) await this.render(payload, request);
    else this.arrived = { payload, request };
  }

  /**
   * The document is too complex to render: its text, or nothing, as the user
   * says. A tab asks one question at a time: a read that fails so while it is
   * asked (the file saved again meanwhile) is answered by the same question.
   */
  private async tooComplex(request: Request, problem: TooComplex, id: number): Promise<void> {
    this.request = undefined;
    this.paintButton();
    const asking = this.question !== undefined;
    this.question = { request, id };
    if (asking) return;
    const plain = await this.host.askTooComplex(this, problem);
    const asked = this.question;
    this.question = undefined;
    // Another read, or closing the tab, settled it meanwhile.
    if (this.closed || asked.id !== this.latest || this.request) return;
    if (plain) void this.load({ ...asked.request, plain: true });
    // A new tab that shows nothing goes; a page already shown stays as it was.
    else if (!this.doc && asked.request.kind === 'open') this.host.failed(this);
  }

  private failed(request: Request, error: unknown): void {
    this.request = undefined;
    this.paintButton();
    this.host.toast(errorText(error));
    if (!this.doc) {
      if (request.kind === 'open') this.host.failed(this);
    } else if (this.stale || this.overtaken) {
      // Also puts the backend back on the page that is on screen.
      const kind = this.stale ? 'changed' : 'reload';
      this.stale = this.overtaken = false;
      void this.load({ path: this.doc.path, place: { scrollY: 0 }, kind, plain: this.doc.plain });
    }
  }

  private async render(payload: DocumentPayload, request: Request): Promise<void> {
    const reading = request.kind !== 'open';
    // Read now, not when asked: the user may have scrolled while it loaded.
    const place = reading ? { scrollY: this.scroller.scrollTop } : request.place;
    if (!reading) this.history.reset(place);
    this.doc = payload;
    this.path = payload.path;
    this.paintButton();

    const theme = this.host.theme();
    this.drawnTheme = theme;
    // Sanitized by the backend. Parsed in a template, where no image loads
    // yet, so that a held-back one is never asked for.
    const template = document.createElement('template');
    template.innerHTML = payload.html;
    holdBackImages(template.content, payload.blockedImages ?? [], (index) => this.allowImage(payload, index));
    this.page.replaceChildren(template.content);
    const drawings = renderFrontendDiagrams(this.page, theme, undefined, payload.diagramLimit);
    const math = renderMath(this.page);
    flushBuffered(this.page, payload.version, this.early);

    buildToc(this.toc, payload.toc, (id) => this.jumpTo(id));
    this.status.words = payload.wordCount;
    if (request.kind === 'changed') {
      this.status.refresh = { kind: 'refreshed', time: this.host.now().toTimeString().slice(0, 5) };
    } else if (!reading) {
      this.status.refresh = undefined;
    }
    this.countDiagrams();
    this.goToPlace(place);
    this.highlightHeading();
    this.host.changed(this);

    await this.attempt(Promise.all([drawings, math]));
    if (this.doc === payload) this.settle();
  }

  // Section history.

  canBack(): boolean {
    return this.history.canBack();
  }

  canForward(): boolean {
    return this.history.canForward();
  }

  back(): void {
    this.step(() => this.history.back());
  }

  forward(): void {
    this.step(() => this.history.forward());
  }

  private step(move: () => Entry | undefined): void {
    if (!this.doc) return;
    this.noteScroll();
    const entry = move();
    if (!entry) return;
    this.goToPlace(entry);
    this.highlightHeading();
    this.host.changed(this);
  }

  /** A jump within the document, from the contents or a `#` link: one more entry in the history. */
  jumpTo(id: string): void {
    if (!this.doc) return;
    this.noteScroll();
    this.scrollToHeading(id);
    this.history.push({ fragment: id, scrollY: this.scroller.scrollTop });
    this.host.changed(this);
  }

  /** A link from another document led here: go to `fragment`, adding nothing to the history. */
  goToFragment(fragment: string): void {
    if (!this.doc) {
      if (this.request?.kind === 'open') this.request.place = { fragment, scrollY: 0 };
      return;
    }
    this.scrollToHeading(fragment);
  }

  /** Notes where the reader is in the history's current entry. */
  private noteScroll(): void {
    const entry = this.history.current();
    if (!entry) return;
    entry.scrollY = this.scroller.scrollTop;
    // Once the reader scrolled away from the heading, the place is where they were.
    if (entry.fragment !== undefined && this.jump?.id !== entry.fragment) delete entry.fragment;
  }

  // The place on the page.

  private heading(id: string): Element | undefined {
    // Only in the document: raw HTML may repeat any id.
    return [...this.page.querySelectorAll('[id]')].find((el) => el.id === id);
  }

  private scrollToHeading(id: string): void {
    this.settling = undefined;
    const heading = this.heading(id);
    heading?.scrollIntoView?.();
    this.noteJump(id, heading);
    this.highlightHeading();
  }

  private goToPlace(place: Place): void {
    const heading = place.fragment === undefined ? undefined : this.heading(place.fragment);
    if (heading) heading.scrollIntoView?.();
    else this.scroller.scrollTop = place.scrollY;
    this.noteJump(place.fragment, heading);
    this.settling = { place, at: this.scroller.scrollTop };
  }

  private noteJump(id: string | undefined, heading: Element | undefined): void {
    this.jump =
      id !== undefined && heading
        ? { id, offset: heading.getBoundingClientRect().top - this.scroller.getBoundingClientRect().top }
        : undefined;
  }

  /** Goes to the place again as diagrams arrive, until the reader scrolls. */
  private settle(): void {
    if (!this.settling) return;
    if (this.scroller.scrollTop !== this.settling.at) this.settling = undefined;
    else this.goToPlace(this.settling.place);
  }

  private highlightHeading(): void {
    // A hidden page has no layout to read.
    if (this.scroller.hidden) return;
    const base = this.scroller.getBoundingClientRect().top - this.scroller.scrollTop;
    const headings = (this.doc?.toc ?? []).flatMap(({ id }) => {
      const el = this.heading(id);
      return el ? [{ id, top: el.getBoundingClientRect().top - base }] : [];
    });
    // Once the reader scrolls, the jump is over, even if they come back to the same place.
    if (this.jump && !jumpHolds(headings, this.scroller.scrollTop, this.jump)) this.jump = undefined;
    showActiveHeading(this.toc, activeHeadingId(headings, this.scroller.scrollTop, this.jump));
  }

  // Events from the backend.

  onDiagramReady(msg: BackendResult): void {
    const version = this.doc?.version ?? 0;
    // It can arrive before the `open_document` that asked for it returns.
    if (msg.version > version) bufferBackendResult(this.early, msg);
    else applyBackendResult(this.page, version, msg);
  }

  /** The user asked for an image held back for its size; true once it may load. */
  private async allowImage(payload: DocumentPayload, index: number): Promise<boolean> {
    if (this.doc !== payload) return false;
    try {
      await this.host.invoke('allow_image', { tab: this.id, version: payload.version, index });
      return this.doc === payload;
    } catch (error) {
      this.host.toast(errorText(error));
      return false;
    }
  }

  /** The user asked to draw `el`, a diagram that waited for its size. */
  async drawLarge(el: HTMLElement): Promise<void> {
    const doc = this.doc;
    if (!doc || el.dataset.state !== 'large') return;
    // Shows it waiting at once; a frontend diagram is drawn here.
    const drawing = drawLargeDiagram(el, this.drawnTheme ?? this.host.theme());
    const id = el.dataset.id;
    if (id !== undefined) {
      try {
        await this.host.invoke('draw_large_diagram', { tab: this.id, version: doc.version, id });
      } catch (error) {
        const failed = { type: 'failed', detail: errorText(error) } as const;
        // Does nothing if another page is shown by now.
        applyBackendResult(this.page, this.doc?.version ?? 0, { version: doc.version, id, error: failed });
      }
    }
    await this.attempt(drawing);
  }

  async allowTikz(always: boolean): Promise<void> {
    if (!this.doc) return;
    const { path, version } = this.doc;
    try {
      await this.host.invoke('allow_tikz', { tab: this.id, path, version, always });
    } catch (error) {
      const waiting = this.page.querySelectorAll<HTMLElement>(
        '.diagram[data-lang="tikz"][data-state="pending"][data-consent="allowed"]',
      );
      for (const el of waiting) {
        const failed = { type: 'failed', detail: errorText(error) } as const;
        // Does nothing if another page is shown by now.
        applyBackendResult(this.page, this.doc?.version ?? 0, { version, id: el.dataset.id ?? '', error: failed });
      }
    }
  }

  /** Says in the status bar that a file was only shown in its folder. */
  revealed(path: string): void {
    this.status.refresh = { kind: 'revealed', name: fileName(path) };
    this.host.changed(this);
  }

  // The tab row and the status bar.

  private paintButton(): void {
    this.label.textContent = this.title;
    this.handle.title = this.path;
    this.close.setAttribute('aria-label', t('closeTab', { name: this.title }));
    this.button.classList.toggle('loading', this.loading);
    this.handle.setAttribute('aria-busy', String(this.loading));
  }

  private countDiagrams(): void {
    const total = this.doc ? this.doc.frontendDiagrams + this.doc.backendDiagrams : 0;
    // Finished: drawn, failed or skipped. Waiting for consent, or for the user to ask, is not.
    const unfinished = this.page.querySelectorAll(
      '.diagram[data-state="pending"], .diagram[data-state="consent"], .diagram[data-state="large"]',
    ).length;
    const done = Math.max(0, total - unfinished);
    const was = this.status.diagrams;
    if (total ? was?.done === done && was.total === total : !was) return;
    this.status.diagrams = total ? { done, total } : undefined;
    this.host.changed(this);
  }

  /** Reports the failure of something nothing else waits for. */
  private async attempt(work: Promise<unknown>): Promise<void> {
    try {
      await work;
    } catch (error) {
      this.host.toast(errorText(error));
    }
  }
}
