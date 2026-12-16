// The menu bar, drawn by the page so that it follows the theme (design option
// B). It knows nothing of the application: what it shows comes from a model of
// `MenuSpec`s, read again each time a menu opens. The keyboard reaches it
// through `handleKey`, which the window calls for every key event first.

export type MenuItem =
  | {
      kind: 'action';
      label: string;
      /** Shown dimmer after the label, as a file's folder. */
      detail?: string;
      /** The tooltip and the accessible name, when the label alone does not say it all. */
      title?: string;
      shortcut?: string;
      disabled?: boolean;
      run: () => void;
    }
  | { kind: 'radio'; label: string; checked: boolean; run: () => void }
  /** A setting that is on or off. */
  | { kind: 'check'; label: string; checked: boolean; run: () => void }
  | { kind: 'submenu'; label: string; disabled?: boolean; items: () => MenuItem[] }
  | { kind: 'separator' };

export interface MenuSpec {
  label: string;
  /** The access key: Alt and this letter open the menu. */
  key: string;
  items: () => MenuItem[];
  /** Brings what the items show up to date; they are read again once it is done. */
  prepare?: () => Promise<void>;
}

/** One open menu: the top one, or a submenu of the level above it. */
interface Level {
  menu: HTMLElement;
  items: MenuItem[];
  /** One element per item; separators are not chosen. */
  nodes: HTMLElement[];
  /** Index of the item the keyboard is on, or -1. */
  active: number;
  /** The submenu item it opened from, for submenus. */
  opener?: HTMLElement;
}

const choosable = (item: MenuItem) => item.kind !== 'separator' && !('disabled' in item && item.disabled);

let ids = 0;

export class MenuBar {
  private titles: HTMLButtonElement[] = [];
  private popups: HTMLElement[] = [];
  private specs: MenuSpec[] = [];
  /** The menu that is open, by index, and its levels; -1 for none. */
  private openIndex = -1;
  private levels: Level[] = [];
  /** Where the focus was before the menu bar took it. */
  private returnFocus: Element | null = null;
  /** Alt went down with no other key yet. */
  private altAlone = false;

  constructor(
    private root: HTMLElement,
    private model: () => MenuSpec[],
    label: string,
  ) {
    this.build(label);
    // Capturing: a click anywhere else closes the menu before it does anything.
    document.addEventListener(
      'pointerdown',
      (event) => {
        // Alt then a click was not Alt alone.
        this.altAlone = false;
        if (this.openIndex >= 0 && !this.root.contains(event.target as Node)) this.close(false);
      },
      true,
    );
    // Alt+Tab: the Alt released later is not Alt alone either.
    window.addEventListener('blur', () => (this.altAlone = false));
  }

  /** Builds the titles again, as for another language. */
  relabel(label: string): void {
    const open = this.openIndex;
    this.close(false);
    this.build(label);
    if (open >= 0) this.titles[open]?.focus();
  }

  private build(label: string): void {
    this.specs = this.model();
    const bar = document.createElement('div');
    bar.setAttribute('role', 'menubar');
    bar.setAttribute('aria-label', label);
    this.titles = [];
    this.popups = [];
    this.specs.forEach((spec, index) => {
      const wrap = document.createElement('div');
      wrap.className = 'menu-top';
      wrap.setAttribute('role', 'none');
      const title = document.createElement('button');
      title.type = 'button';
      title.className = 'menu-title';
      title.id = `menu-title-${++ids}`;
      title.setAttribute('role', 'menuitem');
      title.setAttribute('aria-haspopup', 'menu');
      title.setAttribute('aria-expanded', 'false');
      title.tabIndex = index === 0 ? 0 : -1;
      title.append(...withAccessKey(spec.label, spec.key));
      title.addEventListener('click', () => (this.openIndex === index ? this.close(true) : this.open(index, false)));
      title.addEventListener('mouseenter', () => {
        if (this.openIndex >= 0 && this.openIndex !== index) this.open(index, false);
      });
      const popup = document.createElement('div');
      popup.className = 'menu';
      popup.setAttribute('role', 'menu');
      popup.setAttribute('aria-labelledby', title.id);
      popup.hidden = true;
      wrap.append(title, popup);
      bar.append(wrap);
      this.titles.push(title);
      this.popups.push(popup);
    });
    this.root.replaceChildren(bar);
  }

  /** Whether the menu bar has the focus: a title or an item. */
  get active(): boolean {
    return this.root.contains(document.activeElement);
  }

  /** Handles a key of the window; true if it was the menu bar's, and nothing else should act on it. */
  handleKey(event: KeyboardEvent): boolean {
    if (event.type === 'keyup') {
      if (event.key !== 'Alt' || !this.altAlone) return false;
      this.altAlone = false;
      event.preventDefault();
      if (this.active) this.close(true, true);
      else this.enter(0);
      return true;
    }
    if (event.type !== 'keydown') return false;
    if (event.key === 'Alt') {
      this.altAlone = !event.ctrlKey && !event.shiftKey && !event.metaKey;
      return false;
    }
    this.altAlone = false;
    if (event.altKey && !event.ctrlKey && !event.metaKey) {
      const index = this.specs.findIndex((spec) => spec.key.toLowerCase() === event.key.toLowerCase());
      if (index < 0) return this.leaveToWindow(event);
      event.preventDefault();
      if (!this.active) this.returnFocus = document.activeElement;
      this.open(index, true);
      return true;
    }
    if (event.altKey || event.ctrlKey || event.metaKey) return this.leaveToWindow(event);
    if (!this.active) return false;
    const handled = this.levels.length ? this.keyInMenu(event.key) : this.keyOnTitle(event.key);
    if (handled) event.preventDefault();
    // Inside the menu bar no other shortcut applies.
    return true;
  }

  /** A shortcut of the window: an open menu closes first, and the window acts on it. */
  private leaveToWindow(event: KeyboardEvent): false {
    const modifierOnly = ['Control', 'Shift', 'Meta', 'Alt'].includes(event.key);
    if (this.openIndex >= 0 && !modifierOnly) this.close(this.active);
    return false;
  }

  /** Closes every menu; with `refocus`, gives the focus back to where it was (or the title, with `toTitle` false). */
  close(refocus: boolean, leave = true): void {
    const was = this.openIndex;
    for (const popup of this.popups) {
      popup.hidden = true;
      popup.replaceChildren();
    }
    for (const title of this.titles) title.setAttribute('aria-expanded', 'false');
    this.openIndex = -1;
    this.levels = [];
    if (!refocus) return;
    if (!leave && was >= 0) {
      this.titles[was].focus();
      return;
    }
    const back = this.returnFocus;
    this.returnFocus = null;
    if (back instanceof HTMLElement && back.isConnected && !this.root.contains(back)) back.focus();
    // The page itself had it, which takes no focus: the menu bar lets go.
    if (this.root.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
  }

  // Titles.

  private enter(index: number): void {
    this.returnFocus = document.activeElement;
    this.focusTitle(index);
  }

  private focusTitle(index: number): void {
    const count = this.titles.length;
    const i = (index + count) % count;
    this.titles.forEach((title, n) => (title.tabIndex = n === i ? 0 : -1));
    this.titles[i].focus();
  }

  private titleIndex(): number {
    return this.titles.indexOf(document.activeElement as HTMLButtonElement);
  }

  private keyOnTitle(key: string): boolean {
    const index = Math.max(0, this.titleIndex());
    switch (key) {
      case 'ArrowRight':
        this.focusTitle(index + 1);
        return true;
      case 'ArrowLeft':
        this.focusTitle(index - 1);
        return true;
      case 'Home':
        this.focusTitle(0);
        return true;
      case 'End':
        this.focusTitle(-1);
        return true;
      case 'ArrowDown':
      case 'Enter':
      case ' ':
        this.open(index, true);
        return true;
      case 'ArrowUp':
        this.open(index, true, true);
        return true;
      case 'Escape':
        this.close(true);
        return true;
      case 'Tab':
        this.close(true);
        return false;
    }
    return false;
  }

  // Menus.

  /** Opens menu `index`, with the keyboard on its first item (or last). */
  private open(index: number, keyboard: boolean, fromEnd = false): void {
    if (this.openIndex < 0 && !this.active) this.returnFocus = document.activeElement;
    this.close(false);
    const count = this.titles.length;
    index = (index + count) % count;
    const spec = this.specs[index];
    this.openIndex = index;
    const title = this.titles[index];
    this.titles.forEach((t, n) => (t.tabIndex = n === index ? 0 : -1));
    title.setAttribute('aria-expanded', 'true');
    const popup = this.popups[index];
    popup.hidden = false;
    const level = this.fill(popup, spec.items());
    this.levels = [level];
    place(popup, title.getBoundingClientRect(), 'below');
    if (keyboard) this.move(level, fromEnd ? -1 : 1, fromEnd ? level.items.length : -1);
    else title.focus();
    void spec.prepare?.().then(
      () => this.refresh(index),
      () => {},
    );
  }

  /** Reads the items of the open menu again, keeping the keyboard where it was. */
  private refresh(index: number): void {
    if (this.openIndex !== index || !this.levels.length) return;
    const top = this.levels[0];
    const had = top.menu.contains(document.activeElement);
    const active = top.active;
    this.levels.splice(1).forEach((level) => level.menu.remove());
    const fresh = this.fill(top.menu, this.specs[index].items());
    this.levels = [fresh];
    if (had && active >= 0) this.focusItem(fresh, Math.min(active, fresh.items.length - 1));
  }

  private fill(menu: HTMLElement, items: MenuItem[]): Level {
    const level: Level = { menu, items, nodes: [], active: -1 };
    menu.replaceChildren(
      ...items.map((item, index) => {
        const wrap = document.createElement('div');
        wrap.setAttribute('role', 'none');
        if (item.kind === 'separator') {
          const line = document.createElement('div');
          line.className = 'menu-separator';
          line.setAttribute('role', 'separator');
          level.nodes.push(line);
          return line;
        }
        const node = document.createElement('div');
        node.className = `menu-item menu-${item.kind}`;
        node.tabIndex = -1;
        node.setAttribute(
          'role',
          item.kind === 'radio' ? 'menuitemradio' : item.kind === 'check' ? 'menuitemcheckbox' : 'menuitem',
        );
        const label = document.createElement('span');
        label.className = 'menu-label';
        label.textContent = item.label;
        const shortcut = document.createElement('span');
        shortcut.className = 'menu-shortcut';
        shortcut.textContent = item.kind === 'action' ? (item.shortcut ?? '') : '';
        node.append(label);
        if (item.kind === 'action' && item.detail) {
          const detail = document.createElement('span');
          detail.className = 'menu-detail';
          detail.textContent = item.detail;
          node.classList.add('menu-with-detail');
          node.append(detail);
        }
        node.append(shortcut);
        if (item.kind === 'action' && item.title) {
          node.title = item.title;
          node.setAttribute('aria-label', item.title);
        }
        if (item.kind === 'radio' || item.kind === 'check') node.setAttribute('aria-checked', String(item.checked));
        if (!choosable(item)) node.setAttribute('aria-disabled', 'true');
        if (item.kind === 'submenu') {
          node.setAttribute('aria-haspopup', 'menu');
          node.setAttribute('aria-expanded', 'false');
        }
        node.addEventListener('click', () => this.choose(level, index));
        node.addEventListener('mouseenter', () => {
          this.closeBelow(level);
          if (!choosable(item)) return;
          this.focusItem(level, index);
          if (item.kind === 'submenu') this.openSubmenu(level, false);
        });
        wrap.append(node);
        level.nodes.push(node);
        return wrap;
      }),
    );
    return level;
  }

  private focusItem(level: Level, index: number): void {
    level.active = index;
    level.nodes[index]?.focus();
  }

  /** Moves the keyboard `step` items from `from`, round the menu, past what cannot be chosen. */
  private move(level: Level, step: 1 | -1, from = level.active): void {
    const count = level.items.length;
    for (let n = 1; n <= count; n++) {
      const index = (((from + step * n) % count) + count) % count;
      if (choosable(level.items[index])) return this.focusItem(level, index);
    }
  }

  /** Closes the submenus under `level`. */
  private closeBelow(level: Level): void {
    const depth = this.levels.indexOf(level);
    if (depth < 0) return;
    for (const below of this.levels.splice(depth + 1)) {
      below.opener?.setAttribute('aria-expanded', 'false');
      below.menu.remove();
    }
  }

  private openSubmenu(level: Level, keyboard: boolean): void {
    const item = level.items[level.active];
    const opener = level.nodes[level.active];
    if (item?.kind !== 'submenu' || !choosable(item)) return;
    this.closeBelow(level);
    const menu = document.createElement('div');
    menu.className = 'menu submenu';
    menu.setAttribute('role', 'menu');
    opener.setAttribute('aria-expanded', 'true');
    opener.parentElement!.append(menu);
    const sub = this.fill(menu, item.items());
    sub.opener = opener;
    this.levels.push(sub);
    place(menu, opener.getBoundingClientRect(), 'right');
    if (keyboard) this.move(sub, 1, -1);
  }

  private choose(level: Level, index: number): void {
    const item = level.items[index];
    if (!item || !choosable(item)) return;
    if (item.kind === 'submenu') {
      this.focusItem(level, index);
      this.openSubmenu(level, true);
      return;
    }
    if (item.kind === 'separator') return;
    this.close(true);
    item.run();
  }

  private keyInMenu(key: string): boolean {
    const level = this.levels[this.levels.length - 1];
    switch (key) {
      case 'ArrowDown':
        this.move(level, 1);
        return true;
      case 'ArrowUp':
        this.move(level, -1, level.active < 0 ? level.items.length : level.active);
        return true;
      case 'Home':
        this.move(level, 1, -1);
        return true;
      case 'End':
        this.move(level, -1, level.items.length);
        return true;
      case 'Enter':
      case ' ':
        this.choose(level, level.active);
        return true;
      case 'ArrowRight':
        if (level.items[level.active]?.kind === 'submenu') this.openSubmenu(level, true);
        else this.open(this.openIndex + 1, true);
        return true;
      case 'ArrowLeft':
        if (this.levels.length > 1) this.back();
        else this.open(this.openIndex - 1, true);
        return true;
      case 'Escape':
        if (this.levels.length > 1) this.back();
        else this.close(true, false);
        return true;
      case 'Tab':
        this.close(true);
        return true;
    }
    return false;
  }

  /** Leaves a submenu for the item that opened it. */
  private back(): void {
    const sub = this.levels[this.levels.length - 1];
    const parent = this.levels[this.levels.length - 2];
    this.closeBelow(parent);
    sub.opener?.focus();
  }
}

/** The label with its access key underlined: in it if it has the letter, else after it as `(K)`. */
function withAccessKey(label: string, key: string): Node[] {
  const at = label.toLowerCase().indexOf(key.toLowerCase());
  const mark = (text: string) => {
    const u = document.createElement('u');
    u.textContent = text;
    return u;
  };
  if (at >= 0) {
    return [label.slice(0, at), mark(label[at]), label.slice(at + 1)].map((part) =>
      typeof part === 'string' ? document.createTextNode(part) : part,
    );
  }
  return [document.createTextNode(`${label}(`), mark(key.toUpperCase()), document.createTextNode(')')];
}

/** Puts a menu below its title, or beside its item, inside the window. */
function place(menu: HTMLElement, anchor: DOMRect, where: 'below' | 'right'): void {
  const left = where === 'below' ? anchor.left : anchor.right;
  const top = where === 'below' ? anchor.bottom : anchor.top - 4;
  menu.style.left = `${left}px`;
  menu.style.top = `${top}px`;
  // Measured once it is in the page; jsdom measures nothing.
  const box = menu.getBoundingClientRect();
  if (box.width && box.right > window.innerWidth) {
    menu.style.left = `${Math.max(0, where === 'below' ? window.innerWidth - box.width : anchor.left - box.width)}px`;
  }
  if (box.height && box.bottom > window.innerHeight) {
    menu.style.top = `${Math.max(0, window.innerHeight - box.height)}px`;
  }
}
