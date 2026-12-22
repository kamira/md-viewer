// What the window does: its tabs, opening files into them, and keeping the
// shell in step with the tab on screen. Everything outside the page is reached
// through `Host`; each document lives in a `Tab`.

import type { InvokeArgs } from '@tauri-apps/api/core';
import { hooks, type BackendResult, type Theme } from './diagrams';
import {
  errorText,
  language,
  onLanguageChange,
  resolveLanguage,
  setLanguage,
  t,
  type LanguageSetting,
  type MessageId,
} from './i18n';
import { classifyHref } from './nav';
import type { PrintedTab } from './print';
import { statusText, Tab, type TabHost } from './tab';
import { askTooComplex, PROJECT_URL, showAbout, showShortcuts } from './ui/dialogs';
import { closeLightbox, installLightbox } from './ui/lightbox';
import { MenuBar, type MenuItem, type MenuSpec } from './ui/menu';
import { pathLabel } from './ui/pathLabel';
import { labelShell, resizableToc, setTocWidth, showEmpty, showToast, type Shell } from './ui/shell';

export type { DocumentPayload } from './tab';

export type ThemeSetting = 'system' | 'light' | 'dark';

/** The settings file, as far as the window reads it. */
export interface Settings {
  theme: ThemeSetting;
  toc_width: number;
  toc_visible: boolean;
  recent_files: string[];
  /** Anything but `zh-TW` or `en` means the system's language. */
  language?: LanguageSetting;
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
  /** The system's language tag, such as `zh-TW` or `en-US`. */
  systemLanguage(): string;
  /** Closes the window with every tab. */
  exit(): void;
  appVersion(): Promise<string>;
}

const THEMES: ThemeSetting[] = ['system', 'light', 'dark'];
const THEME_BUTTON: Record<ThemeSetting, [icon: string, name: MessageId]> = {
  system: ['◐', 'themeSystem'],
  light: ['☀', 'themeLight'],
  dark: ['☾', 'themeDark'],
};
const LANGUAGES: [LanguageSetting, MessageId][] = [
  ['system', 'langSystem'],
  ['zh-TW', 'langZh'],
  ['en', 'langEn'],
];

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
  /** 結束 was chosen while printing: the window closes once the PDF is written. */
  private exitHeld = false;
  /**
   * The backend has forgotten the tabs of an earlier page in this window.
   * A file dropped or sent before then waits, or the reset would wipe its tab.
   */
  private started = false;
  private languageSetting: LanguageSetting = 'system';
  /** The recent files, as last read from the settings. */
  private recent: string[] = [];
  readonly menu: MenuBar;
  private tabHost: TabHost;

  constructor(
    private shell: Shell,
    private host: Host,
  ) {
    shell.back.addEventListener('click', () => this.back());
    shell.forward.addEventListener('click', () => this.forward());
    shell.tocButton.addEventListener('click', () => this.toggleToc());
    shell.themeButton.addEventListener('click', () => this.cycleTheme());
    resizableToc(shell, (tocWidth) => this.save({ tocWidth }));
    shell.tabRow.addEventListener('keydown', (event) => this.tabRowKey(event));
    hooks.onConsent = (root, always) => void this.tabs.find((t) => t.page === root)?.allowTikz(always);
    hooks.onOpenSettings = () => void this.attempt(this.host.invoke('open_settings_file'));
    hooks.onDrawLarge = (root, el) => void this.tabs.find((t) => t.page === root)?.drawLarge(el);
    installLightbox(shell);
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
      askTooComplex: (tab, problem) => askTooComplex(this.shell, tab.title, problem, () => this.tabs.includes(tab)),
    };
    this.menu = new MenuBar(shell.menuBar, () => this.menus(), t('menuBar'));
    onLanguageChange(() => this.relabel());
    this.showTheme();
    this.showCurrent();
  }

  async start(): Promise<void> {
    const settings = await this.host.invoke<Settings>('get_settings');
    this.theme = settings.theme;
    this.languageSetting = settings.language === 'zh-TW' || settings.language === 'en' ? settings.language : 'system';
    this.applyLanguage();
    setTocWidth(this.shell, settings.toc_width);
    this.shell.tocPane.hidden = this.shell.divider.hidden = !settings.toc_visible;
    this.showTheme();
    // Tabs of an earlier page in this window (a reload) are gone.
    await this.attempt(this.host.invoke('reset_tabs'));
    this.started = true;
    // This takes whatever a later launch left meanwhile too.
    this.requestHeld = false;
    const paths = (await this.host.invoke<string[]>('take_open_paths')) ?? [];
    this.recent = settings.recent_files;
    if (paths.length === 0 && this.held.length === 0) this.showEmpty();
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
      closeLightbox(this.shell);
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
      closeLightbox(this.shell);
      this.current = undefined;
      const next = this.tabs[index] ?? this.tabs[index - 1];
      if (next) this.select(next);
    }
    this.showCurrent();
    if (this.tabs.length === 0) {
      void this.readRecent().then(() => this.tabs.length === 0 && this.showEmpty());
    }
  }

  /** Moves to the next tab, or with -1 the one before, round the row. */
  cycle(step: 1 | -1): void {
    if (!this.current || this.tabs.length < 2) return;
    const index = this.tabs.indexOf(this.current);
    this.select(this.tabs[(index + step + this.tabs.length) % this.tabs.length]);
  }

  /** ← / → (round the row), Home and End on a focused tab select another, as tab rows do. */
  private tabRowKey(event: KeyboardEvent): void {
    const target = event.target as HTMLElement;
    if (target.getAttribute('role') !== 'tab' || event.altKey || event.ctrlKey || event.metaKey) return;
    const index = this.tabs.findIndex((tab) => tab.button.contains(target));
    const count = this.tabs.length;
    const next =
      event.key === 'ArrowRight' ? (index + 1) % count
      : event.key === 'ArrowLeft' ? (index - 1 + count) % count
      : event.key === 'Home' ? 0
      : event.key === 'End' ? count - 1
      : -1;
    if (index < 0 || next < 0) return;
    event.preventDefault();
    const tab = this.tabs[next];
    this.select(tab);
    if (this.current === tab) tab.focus();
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
      return this.toast(errorText(error));
    }
    // The tab closed or read its document again meanwhile: the click is out of date.
    if (tab.doc !== from || !this.tabs.includes(tab)) return;
    if (target.type === 'markdown') await this.open(target.path, target.fragment ?? undefined);
    else if (target.type === 'missing') this.toast(t('linkMissing', { path: target.path }));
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
    if (!markdown.length && paths.length) this.toast(t('onlyMarkdown'));
  }

  // Input.

  handleKey(event: KeyboardEvent): void {
    // A dialog keeps the menu bar out of reach; the menu bar takes its own keys first.
    if (!document.querySelector('dialog[open]') && this.menu.handleKey(event)) return;
    if (event.type !== 'keydown') return;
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
    const label = t('theme', { name: t(name) });
    this.shell.themeButton.textContent = icon;
    this.shell.themeButton.title = label;
    this.shell.themeButton.setAttribute('aria-label', label);
    document.documentElement.dataset.theme = this.resolvedTheme();
  }

  private cycleTheme(): void {
    this.setTheme(THEMES[(THEMES.indexOf(this.theme) + 1) % THEMES.length]);
  }

  setTheme(theme: ThemeSetting): void {
    this.changeTheme(() => (this.theme = theme));
    this.save({ theme });
  }

  // Language.

  /** Switches the interface language at once and remembers it. */
  setLanguageSetting(setting: LanguageSetting): void {
    this.languageSetting = setting;
    this.applyLanguage();
    this.save({ language: setting });
  }

  private applyLanguage(): void {
    setLanguage(resolveLanguage(this.languageSetting, this.host.systemLanguage()));
    document.documentElement.lang = language() === 'zh-TW' ? 'zh-Hant' : 'en';
  }

  /** Says everything of the window again in the interface language. */
  private relabel(): void {
    document.documentElement.lang = language() === 'zh-TW' ? 'zh-Hant' : 'en';
    labelShell(this.shell);
    this.menu.relabel(t('menuBar'));
    this.showTheme();
    for (const tab of this.tabs) tab.relabel();
    this.showCurrent();
    // A hidden empty screen is built again when it is shown.
    if (this.shell.empty.hidden) this.shell.empty.replaceChildren();
    else this.showEmpty();
  }

  // The menu bar.

  /** What the menu bar shows, read each time a menu opens. */
  private menus(): MenuSpec[] {
    const action = (label: MessageId, run: () => unknown, extra: { shortcut?: string; disabled?: boolean } = {}) =>
      ({ kind: 'action', label: t(label), run: () => void run(), ...extra }) as const;
    const separator = { kind: 'separator' } as const;
    const recent = (): MenuItem[] =>
      this.recent.length
        ? this.recent.map((path): MenuItem => {
            const { name, folder } = pathLabel(path);
            return { kind: 'action', label: name, detail: folder, title: path, run: () => void this.openRecent(path) };
          })
        : [action('menuNoRecent', () => {}, { disabled: true })];
    // While printing, none of these would act.
    const noDocument = () => this.printing || !this.current?.doc;
    return [
      {
        label: t('menuFile'),
        key: 'F',
        prepare: () => this.readRecent(),
        items: () => [
          action('menuOpen', () => this.pickAndOpen(), { shortcut: 'Ctrl+O' }),
          {
            kind: 'submenu',
            label: t('menuRecent'),
            items: () => [
              ...recent(),
              separator,
              action('menuClearRecent', () => this.clearRecent(), { disabled: this.recent.length === 0 }),
            ],
          },
          separator,
          // Through the buttons, as the keys do: printing has one way in.
          action('menuPrint', () => this.shell.printButton.click(), { shortcut: 'Ctrl+P', disabled: noDocument() }),
          action('menuExport', () => this.shell.exportButton.click(), {
            shortcut: 'Ctrl+Shift+E',
            disabled: noDocument(),
          }),
          action('menuCloseTab', () => this.close(), { shortcut: 'Ctrl+W', disabled: this.printing || !this.current }),
          separator,
          action('menuExit', () => this.exit()),
        ],
      },
      {
        label: t('menuView'),
        key: 'V',
        items: () => [
          { kind: 'check', label: t('menuToc'), checked: !this.shell.tocPane.hidden, run: () => this.toggleToc() },
          {
            kind: 'submenu',
            label: t('menuTheme'),
            items: () =>
              THEMES.map((theme) => ({
                kind: 'radio',
                label: t(THEME_BUTTON[theme][1]),
                checked: this.theme === theme,
                run: () => this.setTheme(theme),
              })),
          },
          {
            kind: 'submenu',
            label: t('menuLanguage'),
            items: () =>
              LANGUAGES.map(([setting, label]) => ({
                kind: 'radio',
                label: t(label),
                checked: this.languageSetting === setting,
                run: () => this.setLanguageSetting(setting),
              })),
          },
        ],
      },
      {
        label: t('menuHelp'),
        key: 'H',
        items: () => [
          action('menuShortcuts', () => showShortcuts(this.shell)),
          action('menuProject', () => this.attempt(this.host.openUrl(PROJECT_URL))),
          action('menuAbout', () => this.showAbout()),
        ],
      },
    ];
  }

  private async showAbout(): Promise<void> {
    let version = '';
    try {
      version = await this.host.appVersion();
    } catch {
      // The dialog still says the rest.
    }
    showAbout(this.shell, version, (url) => void this.attempt(this.host.openUrl(url)));
  }

  private async readRecent(): Promise<void> {
    try {
      this.recent = (await this.host.invoke<Settings>('get_settings')).recent_files;
    } catch {
      // The list as last read.
    }
  }

  /** Opens a recent file, unless it is gone: then it leaves the list, and says so. */
  async openRecent(path: string): Promise<void> {
    let exists = true;
    try {
      exists = await this.host.invoke<boolean>('check_recent', { path });
    } catch {
      // Opening says for itself what is wrong with the file.
    }
    if (exists) return this.open(path);
    this.recent = this.recent.filter((p) => p !== path);
    if (!this.shell.empty.hidden) this.showEmpty();
    this.toast(t('recentMissing', { path }));
  }

  private async clearRecent(): Promise<void> {
    await this.attempt(this.host.invoke('clear_recent'));
    this.recent = [];
    if (!this.shell.empty.hidden) this.showEmpty();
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
    if (on) return;
    if (this.exitHeld) return this.host.exit();
    void this.release();
  }

  private exit(): void {
    if (this.printing) this.exitHeld = true;
    else this.host.exit();
  }

  /** Only the tab on screen is drawn again now; the others when they are shown. */
  private changeTheme(change: () => void): void {
    change();
    // Its copy of a drawing would keep the old colours.
    closeLightbox(this.shell);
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
    const status = statusText(tab?.status);
    shell.statusRefresh.textContent = status.refresh;
    shell.statusDiagrams.textContent = status.diagrams;
    shell.statusWords.textContent = status.words;
  }

  private showEmpty(): void {
    showEmpty(this.shell, this.recent, (path) => void this.openRecent(path));
  }

  private toast(message: string): void {
    showToast(this.shell, message);
  }

  private save(change: {
    theme?: ThemeSetting;
    tocWidth?: number;
    tocVisible?: boolean;
    language?: LanguageSetting;
  }): void {
    void this.attempt(this.host.invoke('update_ui_settings', change));
  }

  /** Reports the failure of something nothing else waits for. */
  private async attempt(work: Promise<unknown>): Promise<void> {
    try {
      await work;
    } catch (error) {
      this.toast(errorText(error));
    }
  }
}
