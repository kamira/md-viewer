// What the window does: showing documents, moving between them, and keeping
// the shell in step. Everything outside the page is reached through `Host`.

import type { InvokeArgs } from '@tauri-apps/api/core';
import {
  applyBackendResult,
  bufferBackendResult,
  flushBuffered,
  hooks,
  redrawFrontendDiagrams,
  renderFrontendDiagrams,
  renderMath,
  type BackendResult,
  type Theme,
} from './diagrams';
import { classifyHref, fileName, History } from './nav';
import { resizableToc, setTocWidth, showEmpty, showToast, type Shell } from './ui/shell';
import { activeHeadingId, buildToc, jumpHolds, showActiveHeading, type Jump, type TocEntry } from './ui/toc';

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
}

export type ThemeSetting = 'system' | 'light' | 'dark';

/** The settings file, as far as the window reads it. */
export interface Settings {
  theme: ThemeSetting;
  toc_width: number;
  toc_visible: boolean;
  recent_files: string[];
}

type LinkTarget =
  | { type: 'markdown'; path: string; fragment: string | null }
  | { type: 'other' | 'missing'; path: string };

export interface Host {
  invoke<T>(command: string, args?: InvokeArgs): Promise<T>;
  openUrl(url: string): Promise<void>;
  /** A Markdown file the user chose, if any. */
  pickFile(): Promise<string | null>;
  setTitle(title: string): void;
  prefersDark(): boolean;
  now(): Date;
}

/** Where on a page to be: at a heading, or else at a scroll position. */
interface Place {
  fragment?: string;
  scrollY: number;
}

/** A document asked for and not shown yet. */
interface Request {
  path: string;
  place: Place;
  /** `push` adds to the history, `history` moves in it, the others read again. */
  kind: 'push' | 'history' | 'reload' | 'changed';
}

const THEMES: ThemeSetting[] = ['system', 'light', 'dark'];
const THEME_BUTTON: Record<ThemeSetting, [icon: string, name: string]> = {
  system: ['◐', '跟隨系統'],
  light: ['☀', '淺色'],
  dark: ['☾', '深色'],
};

const comparable = (path: string) => path.replace(/\\/g, '/').toLowerCase();

const isMarkdown = (path: string) => /\.(md|markdown)$/i.test(path);

function decoded(fragment: string): string {
  try {
    return decodeURIComponent(fragment);
  } catch {
    return fragment;
  }
}

export class Viewer {
  private history = new History();
  /** The history position of the page on screen. */
  private shownAt = -1;
  private doc?: DocumentPayload;
  private request?: Request;
  /** Only the newest request may change the page. */
  private latest = 0;
  /** The page on screen changed while another one was loading. */
  private stale = false;
  /** A load was given up on, which the backend may still have carried out. */
  private overtaken = false;
  /** Where to be while the page is still growing, and where that put us. */
  private settling?: { place: Place; at: number };
  /** The heading last jumped to, until the reader scrolls. */
  private jump?: Jump;
  private theme: ThemeSetting = 'system';
  private printing = false;

  constructor(
    private shell: Shell,
    private host: Host,
  ) {
    shell.back.addEventListener('click', () => void this.back());
    shell.forward.addEventListener('click', () => void this.forward());
    shell.openButton.addEventListener('click', () => void this.pickAndOpen());
    shell.tocButton.addEventListener('click', () => this.toggleToc());
    shell.themeButton.addEventListener('click', () => this.cycleTheme());
    shell.content.addEventListener('scroll', () => this.highlightHeading(), { passive: true });
    resizableToc(shell, (tocWidth) => this.save({ tocWidth }));
    // Diagrams change state on their own schedule.
    new MutationObserver(() => {
      this.showDiagramCount();
      this.settle();
    }).observe(shell.document, { subtree: true, childList: true, attributeFilter: ['data-state'] });
    hooks.onConsent = (always) => void this.allowTikz(always);
    hooks.onOpenSettings = () => void this.attempt(this.host.invoke('open_settings_file'));
    this.showTheme();
  }

  async start(): Promise<void> {
    const settings = await this.host.invoke<Settings>('get_settings');
    this.theme = settings.theme;
    setTocWidth(this.shell, settings.toc_width);
    this.shell.tocPane.hidden = this.shell.divider.hidden = !settings.toc_visible;
    this.showTheme();
    const path = await this.host.invoke<string | null>('initial_path');
    if (path) await this.open(path);
    else if (!this.doc && !this.request) this.showEmpty(settings.recent_files);
  }

  /** The file of the page on screen. */
  get path(): string | undefined {
    return this.doc?.path;
  }

  // Showing documents.

  open(path: string, fragment?: string): Promise<void> {
    // A move through the history still on its way is given up.
    this.history.goTo(this.shownAt);
    this.showArrows();
    return this.load({ path, place: { fragment, scrollY: 0 }, kind: 'push' });
  }

  reload(): Promise<void> {
    if (!this.doc) return Promise.resolve();
    return this.load(this.request ?? { path: this.doc.path, place: { scrollY: 0 }, kind: 'reload' });
  }

  back(): Promise<void> {
    return this.move(() => this.history.back());
  }

  forward(): Promise<void> {
    return this.move(() => this.history.forward());
  }

  private move(step: () => ReturnType<History['back']>): Promise<void> {
    this.noteScroll();
    const entry = step();
    this.showArrows();
    if (!entry) return Promise.resolve();
    return this.load({ path: entry.path, place: { scrollY: entry.scrollY }, kind: 'history' });
  }

  onDocumentChanged(path: string): void {
    const { request, doc } = this;
    if (request && comparable(path) === comparable(request.path)) {
      // Read it again: what is on the way may be the old content.
      void this.load(request);
    } else if (doc && comparable(path) === comparable(doc.path)) {
      if (request) this.stale = true;
      else void this.load({ path: doc.path, place: { scrollY: 0 }, kind: 'changed' });
    }
  }

  private async load(request: Request): Promise<void> {
    const id = ++this.latest;
    if (this.request) this.overtaken = true;
    this.request = request;
    let payload: DocumentPayload;
    try {
      payload = await this.host.invoke<DocumentPayload>('open_document', { path: request.path });
    } catch (error) {
      if (id === this.latest) this.failed(request, error);
      return;
    }
    if (id !== this.latest || (this.doc && payload.version < this.doc.version)) return;
    this.request = undefined;
    this.stale = this.overtaken = false;
    await this.render(payload, request);
  }

  private failed(request: Request, error: unknown): void {
    this.request = undefined;
    if (request.kind === 'history') this.history.goTo(this.shownAt);
    this.showArrows();
    this.toast(String(error));
    if (!this.doc) {
      void this.host.invoke<Settings>('get_settings').then((s) => this.showEmpty(s.recent_files));
    } else if (this.stale || this.overtaken) {
      // Also puts the backend back on the page that is on screen.
      const kind = this.stale ? 'changed' : 'reload';
      this.stale = this.overtaken = false;
      void this.load({ path: this.doc.path, place: { scrollY: 0 }, kind });
    }
  }

  private async render(payload: DocumentPayload, request: Request): Promise<void> {
    const reading = request.kind === 'reload' || request.kind === 'changed';
    // Read now, not when asked: the user may have scrolled while it loaded.
    const place = reading ? { scrollY: this.shell.content.scrollTop } : request.place;
    if (request.kind === 'push') {
      this.noteScroll();
      this.history.push({ path: payload.path, fragment: place.fragment, scrollY: place.scrollY });
    }
    this.shownAt = this.history.position;
    this.doc = payload;
    this.shell.printButton.disabled = this.shell.exportButton.disabled = false;

    const { document: page, empty } = this.shell;
    empty.hidden = true;
    page.innerHTML = payload.html; // Sanitized by the backend.
    const drawings = renderFrontendDiagrams(page, this.resolvedTheme());
    const math = renderMath(page);
    flushBuffered(page, payload.version);

    buildToc(this.shell.tocList, payload.toc, (id) => this.scrollToHeading(id));
    const folder = payload.path.slice(0, -fileName(payload.path).length).replace(/(?<!:)[\\/]$/, '');
    this.host.setTitle(`${payload.title} — ${folder}`);
    this.shell.statusWords.textContent = `${payload.wordCount.toLocaleString()} 字`;
    if (request.kind === 'changed') {
      const time = this.host.now().toTimeString().slice(0, 5);
      this.shell.statusRefresh.textContent = `已於 ${time} 自動重新整理`;
    } else if (!reading) {
      this.shell.statusRefresh.textContent = '';
    }
    this.showDiagramCount();
    this.showArrows();
    this.goToPlace(place);
    this.highlightHeading();

    await this.attempt(Promise.all([drawings, math]));
    if (this.doc === payload) this.settle();
  }

  // The place on the page.

  private noteScroll(): void {
    // Otherwise the history already points away from the page on screen.
    if (this.history.position === this.shownAt) this.history.updateScroll(this.shell.content.scrollTop);
  }

  private heading(id: string): Element | undefined {
    // Only in the document: raw HTML may repeat any id.
    return [...this.shell.document.querySelectorAll('[id]')].find((el) => el.id === id);
  }

  private scrollToHeading(id: string): void {
    this.settling = undefined;
    const heading = this.heading(id);
    heading?.scrollIntoView?.();
    this.noteJump(id, heading);
    this.highlightHeading();
  }

  private goToPlace(place: Place): void {
    const { content } = this.shell;
    const heading = place.fragment === undefined ? undefined : this.heading(place.fragment);
    if (heading) heading.scrollIntoView?.();
    else content.scrollTop = place.scrollY;
    this.noteJump(place.fragment, heading);
    this.settling = { place, at: content.scrollTop };
  }

  private noteJump(id: string | undefined, heading: Element | undefined): void {
    const { content } = this.shell;
    this.jump =
      id !== undefined && heading
        ? { id, offset: heading.getBoundingClientRect().top - content.getBoundingClientRect().top }
        : undefined;
  }

  /** Goes to the place again as diagrams arrive, until the reader scrolls. */
  private settle(): void {
    if (!this.settling) return;
    if (this.shell.content.scrollTop !== this.settling.at) this.settling = undefined;
    else this.goToPlace(this.settling.place);
  }

  private highlightHeading(): void {
    const { content, tocList } = this.shell;
    const base = content.getBoundingClientRect().top - content.scrollTop;
    const headings = (this.doc?.toc ?? []).flatMap(({ id }) => {
      const el = this.heading(id);
      return el ? [{ id, top: el.getBoundingClientRect().top - base }] : [];
    });
    // Once the reader scrolls, the jump is over, even if they come back to the same place.
    if (this.jump && !jumpHolds(headings, content.scrollTop, this.jump)) this.jump = undefined;
    showActiveHeading(tocList, activeHeadingId(headings, content.scrollTop, this.jump));
  }

  // Events from the backend.

  onDiagramReady(msg: BackendResult): void {
    const version = this.doc?.version ?? 0;
    // It can arrive before the `open_document` that asked for it returns.
    if (msg.version > version) bufferBackendResult(msg);
    else applyBackendResult(this.shell.document, version, msg);
  }

  private async allowTikz(always: boolean): Promise<void> {
    if (!this.doc) return;
    const { path, version } = this.doc;
    try {
      await this.host.invoke('allow_tikz', { path, version, always });
    } catch (error) {
      const waiting = this.shell.document.querySelectorAll<HTMLElement>(
        '.diagram[data-lang="tikz"][data-state="pending"][data-consent="allowed"]',
      );
      for (const el of waiting) {
        const failed = { type: 'failed', message: String(error) } as const;
        // Does nothing if another page is shown by now.
        applyBackendResult(this.shell.document, this.doc?.version ?? 0, { version, id: el.dataset.id ?? '', error: failed });
      }
    }
  }

  // Links and files.

  async followLink(href: string): Promise<void> {
    const kind = classifyHref(href);
    if (kind === 'fragment') return this.scrollToHeading(decoded(href.slice(1)));
    if (kind === 'external') return this.attempt(this.host.openUrl(href.startsWith('//') ? `https:${href}` : href));
    const from = this.doc;
    if (!from) return;
    let target: LinkTarget;
    try {
      target = await this.host.invoke<LinkTarget>('resolve_link', { from: from.path, href });
    } catch (error) {
      return this.toast(String(error));
    }
    // The page changed meanwhile: the click is out of date.
    if (this.doc !== from) return;
    if (target.type === 'markdown') await this.open(target.path, target.fragment ?? undefined);
    else if (target.type === 'missing') this.toast(`找不到 ${target.path}`);
    else await this.attempt(this.openFile(target.path));
  }

  private async openFile(path: string): Promise<void> {
    // The backend decides: open it, or only show where it is.
    const done = await this.host.invoke<'opened' | 'revealed'>('open_file', { path });
    if (done === 'revealed') this.shell.statusRefresh.textContent = `已在資料夾中顯示：${fileName(path)}`;
  }

  async pickAndOpen(): Promise<void> {
    await this.attempt(
      this.host.pickFile().then((path) => (path ? this.open(path) : undefined)),
    );
  }

  openDropped(paths: string[]): void {
    const path = paths.find(isMarkdown);
    if (path) void this.open(path);
    else if (paths.length) this.toast('只能開啟 .md 或 .markdown 檔案');
  }

  // Input.

  handleKey(event: KeyboardEvent): void {
    const key = event.key.toLowerCase();
    const ctrl = event.ctrlKey && !event.altKey;
    let action: () => unknown;
    if (ctrl && !event.shiftKey && key === 'o') action = () => this.pickAndOpen();
    else if (event.altKey && !event.ctrlKey && key === 'arrowleft') action = () => this.back();
    else if (event.altKey && !event.ctrlKey && key === 'arrowright') action = () => this.forward();
    else if (key === 'f5' || (ctrl && key === 'r')) action = () => this.reload();
    // Through the buttons: the webview's own print would not wait for diagrams.
    else if (ctrl && !event.shiftKey && key === 'p') action = () => this.shell.printButton.click();
    else if (ctrl && event.shiftKey && key === 'e') action = () => this.shell.exportButton.click();
    else return;
    event.preventDefault();
    if (!event.repeat) void action();
  }

  /** The side buttons of a mouse: 3 goes back, 4 forward. */
  handleMouseButton(event: MouseEvent): void {
    if (event.button !== 3 && event.button !== 4) return;
    // Also stops the webview's own history.
    event.preventDefault();
    if (event.type === 'mouseup') void (event.button === 3 ? this.back() : this.forward());
  }

  // Theme and contents.

  private resolvedTheme(): Theme {
    // Paper is white.
    if (this.printing) return 'light';
    if (this.theme !== 'system') return this.theme;
    return this.host.prefersDark() ? 'dark' : 'light';
  }

  private showTheme(): void {
    const [icon, name] = THEME_BUTTON[this.theme];
    this.shell.themeButton.textContent = icon;
    this.shell.themeButton.title = `主題：${name}`;
    this.shell.themeButton.setAttribute('aria-label', `主題：${name}`);
    document.documentElement.dataset.theme = this.resolvedTheme();
  }

  private cycleTheme(): void {
    const theme = THEMES[(THEMES.indexOf(this.theme) + 1) % THEMES.length];
    this.changeTheme(() => (this.theme = theme));
    this.save({ theme });
  }

  /** The system's colours changed. */
  systemThemeChanged(): void {
    this.changeTheme(() => {});
  }

  /** Shows the page light for printing, or in its own theme again. */
  setPrinting(on: boolean): void {
    this.changeTheme(() => (this.printing = on));
  }

  private changeTheme(change: () => void): void {
    const before = document.documentElement.dataset.theme;
    change();
    this.showTheme();
    const now = this.resolvedTheme();
    if (now !== before) void this.attempt(redrawFrontendDiagrams(this.shell.document, now));
  }

  private toggleToc(): void {
    const tocVisible = Boolean(this.shell.tocPane.hidden);
    this.shell.tocPane.hidden = this.shell.divider.hidden = !tocVisible;
    this.save({ tocVisible });
  }

  // The status bar and notices.

  private showDiagramCount(): void {
    const total = this.doc ? this.doc.frontendDiagrams + this.doc.backendDiagrams : 0;
    // Finished: drawn, failed or skipped. Waiting for consent is not.
    const unfinished = this.shell.document.querySelectorAll(
      '.diagram[data-state="pending"], .diagram[data-state="consent"]',
    ).length;
    this.shell.statusDiagrams.textContent = total ? `圖表 ${Math.max(0, total - unfinished)}/${total} 完成` : '';
  }

  private showArrows(): void {
    this.shell.back.disabled = !this.history.canBack();
    this.shell.forward.disabled = !this.history.canForward();
  }

  private showEmpty(recent: string[]): void {
    showEmpty(this.shell, recent, (path) => void this.open(path));
  }

  private toast(message: string): void {
    showToast(this.shell, message);
  }

  private save(change: { theme?: ThemeSetting; tocWidth?: number; tocVisible?: boolean }): void {
    void this.attempt(this.host.invoke('update_ui_settings', change));
  }

  /** Reports the failure of something nothing else waits for. */
  private async attempt(work: Promise<unknown>): Promise<void> {
    try {
      await work;
    } catch (error) {
      this.toast(String(error));
    }
  }
}
