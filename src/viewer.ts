// What the window does: its tabs, opening files into them, and keeping the
// shell in step with the tab on screen. Everything outside the page is reached
// through `Host`; each document lives in a `Tab`.

import type { InvokeArgs } from '@tauri-apps/api/core';
import { hooks, type BackendResult, type Theme } from './diagrams';
import { classifyHref } from './nav';
import type { PrintedTab } from './print';
import { Tab, type TabHost } from './tab';
import { resizableToc, setTocWidth, showEmpty, showToast, type Shell } from './ui/shell';

export type { DocumentPayload } from './tab';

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

const THEMES: ThemeSetting[] = ['system', 'light', 'dark'];
const THEME_BUTTON: Record<ThemeSetting, [icon: string, name: string]> = {
  system: ['◐', '跟隨系統'],
  light: ['☀', '淺色'],
  dark: ['☾', '深色'],
};

const APP = 'md-viewer';

/** Paths are absolute by the time they get here; Windows ignores case and takes either slash. */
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
  /** In the order of the tab row. */
  readonly tabs: Tab[] = [];
  /** The tab on screen. */
  current?: Tab;
  private nextId = 1;
  private theme: ThemeSetting = 'system';
  /**
   * A print or export is under way: the tab on screen is what it outputs, so
   * nothing may open a tab or switch to another until it ends.
   */
  private printing = false;
  /** Files asked for while printing, opened once it ends. */
  private held: [path: string, fragment: string | undefined][] = [];
  /** A later launch left files while printing; the backend keeps them until then. */
  private requestHeld = false;
  /**
   * The backend has forgotten the tabs of an earlier page in this window.
   * A file dropped or sent before then waits, or the reset would wipe its tab.
   */
  private started = false;
  private tabHost: TabHost;

  constructor(
    private shell: Shell,
    private host: Host,
  ) {
    shell.back.addEventListener('click', () => this.back());
    shell.forward.addEventListener('click', () => this.forward());
    shell.openButton.addEventListener('click', () => void this.pickAndOpen());
    shell.tocButton.addEventListener('click', () => this.toggleToc());
    shell.themeButton.addEventListener('click', () => this.cycleTheme());
    resizableToc(shell, (tocWidth) => this.save({ tocWidth }));
    hooks.onConsent = (root, always) => void this.tabs.find((t) => t.page === root)?.allowTikz(always);
    hooks.onOpenSettings = () => void this.attempt(this.host.invoke('open_settings_file'));
    this.tabHost = {
      invoke: (command, args) => this.host.invoke(command, args),
      isCurrent: (tab) => tab === this.current,
      changed: (tab) => {
        if (tab === this.current) this.showCurrent();
      },
      theme: () => this.resolvedTheme(),
      now: () => this.host.now(),
      toast: (message) => this.toast(message),
      failed: (tab) => this.close(tab),
    };
    this.showTheme();
    this.showCurrent();
  }

  async start(): Promise<void> {
    const settings = await this.host.invoke<Settings>('get_settings');
    this.theme = settings.theme;
    setTocWidth(this.shell, settings.toc_width);
    this.shell.tocPane.hidden = this.shell.divider.hidden = !settings.toc_visible;
    this.showTheme();
    // Tabs of an earlier page in this window (a reload) are gone.
    await this.attempt(this.host.invoke('reset_tabs'));
    this.started = true;
    // This takes whatever a later launch left meanwhile too.
    this.requestHeld = false;
    const paths = (await this.host.invoke<string[]>('take_open_paths')) ?? [];
    if (paths.length === 0 && this.held.length === 0) this.showEmpty(settings.recent_files);
    await Promise.all([...paths.map((path) => this.open(path)), this.release()]);
  }

  /** Nothing may open a tab before the start or while printing. */
  private get waiting(): boolean {
    return this.printing || !this.started;
  }

  /** Opens what waited, once nothing holds it back. */
  private async release(): Promise<void> {
    if (this.waiting) return;
    const held = this.held;
    this.held = [];
    const opening = held.map(([path, fragment]) => this.open(path, fragment));
    if (this.requestHeld) {
      this.requestHeld = false;
      opening.push(this.openRequested());
    }
    await Promise.all(opening);
  }

  /** Opens the files the backend holds for this window: from the command line, or a later launch. */
  async openRequested(): Promise<void> {
    if (this.waiting) {
      this.requestHeld = true;
      return;
    }
    const paths = await this.host.invoke<string[]>('take_open_paths');
    await Promise.all((paths ?? []).map((path) => this.open(path)));
  }

  // Tabs.

  /** Shows `path` in its tab, opening one if no tab has it, and then goes to `fragment`. */
  open(path: string, fragment?: string): Promise<void> {
    if (this.waiting) {
      this.held.push([path, fragment]);
      return Promise.resolve();
    }
    const open = this.tabs.find((tab) => comparable(tab.path) === comparable(path));
    if (open) {
      this.select(open);
      if (fragment !== undefined) open.goToFragment(fragment);
      return Promise.resolve();
    }
    const tab: Tab = new Tab(
      this.nextId++,
      path,
      this.tabHost,
      () => this.select(tab),
      () => this.close(tab),
    );
    this.tabs.push(tab);
    this.shell.tabRow.append(tab.button);
    this.shell.tocList.append(tab.toc);
    this.shell.content.append(tab.scroller);
    this.select(tab);
    return tab.open(fragment);
  }

  select(tab: Tab): void {
    if (this.printing && tab !== this.current) return;
    if (this.current !== tab) {
      this.current?.hide();
      this.current = tab;
      tab.show();
    }
    this.showCurrent();
  }

  /** Closes `tab`, the current one by default; the one to its right, else left, comes to the front. */
  close(tab: Tab | undefined = this.current): void {
    if (!tab || (this.printing && tab === this.current)) return;
    const index = this.tabs.indexOf(tab);
    if (index < 0) return;
    this.tabs.splice(index, 1);
    tab.dispose();
    if (this.current === tab) {
      this.current = undefined;
      const next = this.tabs[index] ?? this.tabs[index - 1];
      if (next) this.select(next);
    }
    this.showCurrent();
    if (this.tabs.length === 0) {
      void this.host.invoke<Settings>('get_settings').then(
        (s) => this.tabs.length === 0 && this.showEmpty(s.recent_files),
        () => this.tabs.length === 0 && this.showEmpty([]),
      );
    }
  }

  /** Moves to the next tab, or with -1 the one before, round the row. */
  cycle(step: 1 | -1): void {
    if (!this.current || this.tabs.length < 2) return;
    const index = this.tabs.indexOf(this.current);
    this.select(this.tabs[(index + step + this.tabs.length) % this.tabs.length]);
  }

  /** The tab printing and exporting act on. */
  printed(): PrintedTab | undefined {
    const tab = this.current;
    return tab?.doc ? { tab: tab.id, path: tab.doc.path, page: tab.page } : undefined;
  }

  reload(): Promise<void> {
    if (this.printing) return Promise.resolve();
    return this.current?.reload() ?? Promise.resolve();
  }

  back(): void {
    this.current?.back();
  }

  forward(): void {
    this.current?.forward();
  }

  // Events from the backend.

  onDiagramReady(msg: BackendResult): void {
    this.tabs.find((tab) => tab.id === msg.tab)?.onDiagramReady(msg);
  }

  onDocumentChanged(tab: number, path: string): void {
    const shown = this.tabs.find((t) => t.id === tab);
    if (shown && comparable(shown.path) === comparable(path)) shown.onDocumentChanged();
  }

  // Links and files.

  async followLink(href: string): Promise<void> {
    const tab = this.current;
    const kind = classifyHref(href);
    if (kind === 'fragment') return tab?.jumpTo(decoded(href.slice(1)));
    if (kind === 'external') return this.attempt(this.host.openUrl(href.startsWith('//') ? `https:${href}` : href));
    const from = tab?.doc;
    if (!tab || !from) return;
    let target: LinkTarget;
    try {
      target = await this.host.invoke<LinkTarget>('resolve_link', { tab: tab.id, from: from.path, href });
    } catch (error) {
      return this.toast(String(error));
    }
    // The tab closed or read its document again meanwhile: the click is out of date.
    if (tab.doc !== from || !this.tabs.includes(tab)) return;
    if (target.type === 'markdown') await this.open(target.path, target.fragment ?? undefined);
    else if (target.type === 'missing') this.toast(`找不到 ${target.path}`);
    else await this.attempt(this.openFile(tab, target.path));
  }

  private async openFile(tab: Tab, path: string): Promise<void> {
    // The backend decides: open it, or only show where it is.
    const done = await this.host.invoke<'opened' | 'revealed'>('open_file', { tab: tab.id, path });
    if (done === 'revealed') tab.revealed(path);
  }

  async pickAndOpen(): Promise<void> {
    await this.attempt(this.host.pickFile().then((path) => (path ? this.open(path) : undefined)));
  }

  openDropped(paths: string[]): void {
    const markdown = paths.filter(isMarkdown);
    for (const path of markdown) void this.open(path);
    if (!markdown.length && paths.length) this.toast('只能開啟 .md 或 .markdown 檔案');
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
    else if (ctrl && !event.shiftKey && key === 'w') action = () => this.close();
    else if (ctrl && key === 'tab') action = () => this.cycle(event.shiftKey ? -1 : 1);
    else return;
    event.preventDefault();
    // What would open, close, switch or read a tab again waits until printing ends: it does not happen.
    const changesTabs = key === 'o' || key === 'w' || key === 'tab' || key === 'f5' || key === 'r';
    if (this.printing && changesTabs) return;
    if (!event.repeat || key === 'tab') void action();
  }

  /** The side buttons of a mouse: 3 goes back, 4 forward. */
  handleMouseButton(event: MouseEvent): void {
    if (event.button !== 3 && event.button !== 4) return;
    // Also stops the webview's own history.
    event.preventDefault();
    if (event.type === 'mouseup') {
      if (event.button === 3) this.back();
      else this.forward();
    }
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

  /**
   * Shows the page light for printing, or in its own theme again. Meanwhile
   * the tab on screen stays: what was opened in the meantime opens after.
   */
  setPrinting(on: boolean): void {
    this.changeTheme(() => (this.printing = on));
    if (!on) void this.release();
  }

  /** Only the tab on screen is drawn again now; the others when they are shown. */
  private changeTheme(change: () => void): void {
    change();
    this.showTheme();
    this.current?.redraw();
  }

  private toggleToc(): void {
    const tocVisible = Boolean(this.shell.tocPane.hidden);
    this.shell.tocPane.hidden = this.shell.divider.hidden = !tocVisible;
    this.save({ tocVisible });
  }

  // The shell, following the tab on screen.

  private showCurrent(): void {
    const tab = this.current;
    const { shell } = this;
    shell.tabRow.hidden = this.tabs.length === 0;
    if (tab) shell.empty.hidden = true;
    this.host.setTitle(tab ? `${tab.title} — ${APP}` : APP);
    shell.back.disabled = !tab?.canBack();
    shell.forward.disabled = !tab?.canForward();
    shell.printButton.disabled = shell.exportButton.disabled = !tab?.doc;
    shell.statusRefresh.textContent = tab?.status.refresh ?? '';
    shell.statusDiagrams.textContent = tab?.status.diagrams ?? '';
    shell.statusWords.textContent = tab?.status.words ?? '';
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
