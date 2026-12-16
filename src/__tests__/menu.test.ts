// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { MenuBar, type MenuItem, type MenuSpec } from '../ui/menu';

let ran: string[];
let bar: MenuBar;
let root: HTMLElement;
let outside: HTMLButtonElement;
let recent: string[];
let prepared: number;
let printDisabled: boolean;
let theme: string;

const action = (label: string, extra: Partial<MenuItem> = {}): MenuItem =>
  ({ kind: 'action', label, run: () => ran.push(label), ...extra }) as MenuItem;

function specs(): MenuSpec[] {
  return [
    {
      label: '檔案',
      key: 'F',
      prepare: async () => void prepared++,
      items: () => [
        action('開啟', { shortcut: 'Ctrl+O' } as Partial<MenuItem>),
        {
          kind: 'submenu',
          label: '開啟最近的檔案',
          items: () => [...recent.map((path) => action(path)), { kind: 'separator' }, action('清除清單')],
        },
        { kind: 'separator' },
        action('列印', { disabled: printDisabled } as Partial<MenuItem>),
        action('結束'),
      ],
    },
    {
      label: '檢視',
      key: 'V',
      items: () => [
        action('目錄'),
        {
          kind: 'submenu',
          label: '主題',
          items: () =>
            ['system', 'light', 'dark'].map((name) => ({
              kind: 'radio' as const,
              label: name,
              checked: theme === name,
              run: () => void (theme = name),
            })),
        },
      ],
    },
    { label: '說明', key: 'H', items: () => [action('快捷鍵'), action('關於')] },
  ];
}

const key = (k: string, init: KeyboardEventInit = {}, target: EventTarget = document.activeElement ?? document) => {
  const event = new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...init });
  target.dispatchEvent(event);
  bar.handleKey(event);
  return event;
};
const keyup = (k: string, init: KeyboardEventInit = {}) => {
  const event = new KeyboardEvent('keyup', { key: k, bubbles: true, cancelable: true, ...init });
  (document.activeElement ?? document).dispatchEvent(event);
  bar.handleKey(event);
};
const alt = () => {
  key('Alt', { altKey: true });
  keyup('Alt');
};

const titles = () => [...root.querySelectorAll<HTMLElement>('[role="menubar"] > * > [role="menuitem"]')];
const title = (label: string) => titles().find((el) => el.textContent?.startsWith(label))!;
const openMenus = () => [...root.querySelectorAll<HTMLElement>('[role="menu"]')].filter((m) => !m.hidden);
const itemsOf = (menu: HTMLElement) =>
  [...menu.querySelectorAll<HTMLElement>(':scope > * > [role^="menuitem"]')];
const focused = () => {
  const el = document.activeElement;
  return el?.querySelector('.menu-label')?.textContent ?? el?.textContent;
};
const item = (label: string) =>
  [...root.querySelectorAll<HTMLElement>('[role^="menuitem"]')].find((el) => el.querySelector('.menu-label')?.textContent === label)!;

beforeEach(() => {
  ran = [];
  recent = ['D:\\a.md', 'D:\\b.md'];
  prepared = 0;
  printDisabled = true;
  theme = 'light';
  outside = document.createElement('button');
  outside.textContent = 'outside';
  root = document.createElement('div');
  document.body.replaceChildren(root, outside);
  bar = new MenuBar(root, specs, '選單');
  outside.focus();
});

describe('opening and closing', () => {
  it('opens with a click, reads its items then, and closes with a click outside', () => {
    title('檔案').click();
    expect(openMenus()).toHaveLength(1);
    expect(prepared).toBe(1);
    expect(title('檔案').getAttribute('aria-expanded')).toBe('true');
    outside.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true }));
    expect(openMenus()).toHaveLength(0);
    expect(title('檔案').getAttribute('aria-expanded')).toBe('false');
  });

  it('closes when its title is clicked again', () => {
    title('檔案').click();
    title('檔案').click();
    expect(openMenus()).toHaveLength(0);
  });

  it('moves to another menu by hovering, only while one is open', () => {
    title('檢視').dispatchEvent(new MouseEvent('mouseenter'));
    expect(openMenus()).toHaveLength(0);
    title('檔案').click();
    title('檢視').dispatchEvent(new MouseEvent('mouseenter'));
    expect(openMenus()).toHaveLength(1);
    expect(title('檢視').getAttribute('aria-expanded')).toBe('true');
    expect(title('檔案').getAttribute('aria-expanded')).toBe('false');
  });

  it('runs a clicked item and closes, and a disabled one does nothing', () => {
    title('檔案').click();
    item('列印').click();
    expect(ran).toEqual([]);
    expect(openMenus()).toHaveLength(1);
    item('結束').click();
    expect(ran).toEqual(['結束']);
    expect(openMenus()).toHaveLength(0);
  });
});

describe('keyboard', () => {
  it('Alt alone focuses the first menu title, and again leaves the menu bar', () => {
    alt();
    expect(document.activeElement).toBe(title('檔案'));
    expect(openMenus()).toHaveLength(0);
    alt();
    expect(document.activeElement).toBe(outside);
  });

  it('Alt then a window switch or a click does not focus the menu on a later Alt release', () => {
    key('Alt', { altKey: true });
    window.dispatchEvent(new Event('blur'));
    keyup('Alt');
    expect(document.activeElement).toBe(outside);
    key('Alt', { altKey: true });
    outside.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    keyup('Alt');
    expect(document.activeElement).toBe(outside);
  });

  it('a shortcut of the window closes the open menu and is left to the window', () => {
    for (const [k, init] of [
      ['o', { ctrlKey: true }],
      ['w', { ctrlKey: true }],
      ['ArrowLeft', { altKey: true }],
      ['ArrowRight', { altKey: true }],
    ] as const) {
      key('f', { altKey: true });
      expect(openMenus()).toHaveLength(1);
      expect(key(k, init).defaultPrevented, k).toBe(false);
      expect(openMenus(), k).toHaveLength(0);
    }
    // The modifier itself is not a shortcut yet.
    key('f', { altKey: true });
    key('Control', { ctrlKey: true });
    expect(openMenus()).toHaveLength(1);
  });

  it('Alt+arrow does not focus the menu', () => {
    key('Alt', { altKey: true });
    key('ArrowLeft', { altKey: true });
    keyup('Alt');
    expect(document.activeElement).toBe(outside);
  });

  it('Alt+F, Alt+V and Alt+H open their menu at its first item', () => {
    const event = key('f', { altKey: true });
    expect(event.defaultPrevented).toBe(true);
    expect(title('檔案').getAttribute('aria-expanded')).toBe('true');
    expect(focused()).toContain('開啟');
    key('h', { altKey: true });
    expect(title('說明').getAttribute('aria-expanded')).toBe('true');
    expect(focused()).toBe('快捷鍵');
    key('Escape');
    key('Escape');
    key('V', { altKey: true, shiftKey: true });
    expect(title('檢視').getAttribute('aria-expanded')).toBe('true');
  });

  it('leaves Ctrl+Alt and other letters alone', () => {
    expect(key('f', { altKey: true, ctrlKey: true }).defaultPrevented).toBe(false);
    expect(key('x', { altKey: true }).defaultPrevented).toBe(false);
    expect(openMenus()).toHaveLength(0);
  });

  it('moves with the arrows, wrapping and skipping separators and disabled items', () => {
    key('f', { altKey: true });
    key('ArrowDown');
    expect(focused()).toContain('開啟最近的檔案');
    key('ArrowDown');
    expect(focused()).toBe('結束');
    key('ArrowDown');
    expect(focused()).toContain('開啟');
    key('ArrowUp');
    expect(focused()).toBe('結束');
    key('Home');
    expect(focused()).toBe('開啟');
    key('End');
    expect(focused()).toBe('結束');
  });

  it('moves between menus with ← and →, keeping them open', () => {
    key('f', { altKey: true });
    key('ArrowRight');
    expect(title('檢視').getAttribute('aria-expanded')).toBe('true');
    expect(focused()).toBe('目錄');
    key('ArrowRight');
    key('ArrowRight');
    expect(title('檔案').getAttribute('aria-expanded')).toBe('true');
    key('ArrowLeft');
    expect(title('說明').getAttribute('aria-expanded')).toBe('true');
    expect(openMenus()).toHaveLength(1);
  });

  it('opens a submenu with → or Enter and leaves it with ← or Esc', () => {
    key('f', { altKey: true });
    key('ArrowDown');
    key('ArrowRight');
    expect(openMenus()).toHaveLength(2);
    expect(focused()).toBe('D:\\a.md');
    expect(item('開啟最近的檔案').getAttribute('aria-expanded')).toBe('true');
    key('ArrowLeft');
    expect(openMenus()).toHaveLength(1);
    expect(focused()).toContain('開啟最近的檔案');
    key('Enter');
    expect(openMenus()).toHaveLength(2);
    key('Escape');
    expect(openMenus()).toHaveLength(1);
    expect(title('檔案').getAttribute('aria-expanded')).toBe('true');
  });

  it('chooses with Enter or Space, closes, and gives the focus back', () => {
    key('f', { altKey: true });
    key('ArrowDown');
    key('ArrowRight');
    key('ArrowDown');
    key('Enter');
    expect(ran).toEqual(['D:\\b.md']);
    expect(openMenus()).toHaveLength(0);
    expect(document.activeElement).toBe(outside);
    key('h', { altKey: true });
    key(' ');
    expect(ran).toEqual(['D:\\b.md', '快捷鍵']);
  });

  it('Esc closes the menu to its title, and then leaves the menu bar', () => {
    key('v', { altKey: true });
    key('Escape');
    expect(openMenus()).toHaveLength(0);
    expect(document.activeElement).toBe(title('檢視'));
    key('ArrowRight');
    expect(document.activeElement).toBe(title('說明'));
    key('ArrowDown');
    expect(focused()).toBe('快捷鍵');
    key('Escape');
    key('Escape');
    expect(document.activeElement).toBe(outside);
  });

  it('Tab closes everything', () => {
    key('f', { altKey: true });
    key('Tab');
    expect(openMenus()).toHaveLength(0);
    expect(document.activeElement).toBe(outside);
  });
});

describe('accessibility', () => {
  it('has the roles and states of a menu bar', () => {
    const menubar = root.querySelector('[role="menubar"]')!;
    expect(menubar.getAttribute('aria-label')).toBe('選單');
    expect(titles().map((el) => el.getAttribute('aria-haspopup'))).toEqual(['menu', 'menu', 'menu']);
    // One title takes Tab, the others are reached with the arrows.
    expect(titles().map((el) => el.tabIndex)).toEqual([0, -1, -1]);
    key('v', { altKey: true });
    const menu = openMenus()[0];
    expect(menu.getAttribute('aria-labelledby')).toBe(title('檢視').id);
    key('ArrowDown');
    key('ArrowRight');
    const radios = itemsOf(openMenus()[1]);
    expect(radios.map((el) => el.getAttribute('role'))).toEqual(['menuitemradio', 'menuitemradio', 'menuitemradio']);
    expect(radios.map((el) => el.getAttribute('aria-checked'))).toEqual(['false', 'true', 'false']);
    key('ArrowDown');
    key('ArrowDown');
    key('Enter');
    expect(theme).toBe('dark');
    key('v', { altKey: true });
    key('ArrowDown');
    key('ArrowRight');
    expect(itemsOf(openMenus()[1]).map((el) => el.getAttribute('aria-checked'))).toEqual(['false', 'false', 'true']);
  });

  it('marks disabled items and the separators', () => {
    title('檔案').click();
    expect(item('列印').getAttribute('aria-disabled')).toBe('true');
    expect(item('結束').hasAttribute('aria-disabled')).toBe(false);
    expect(openMenus()[0].querySelectorAll('[role="separator"]')).toHaveLength(1);
    printDisabled = false;
    key('Escape');
    title('檔案').click();
    expect(item('列印').hasAttribute('aria-disabled')).toBe(false);
  });

  it('shows the access key and the shortcut of an item', () => {
    expect(title('檔案').textContent).toBe('檔案(F)');
    expect(title('檔案').querySelector('u')?.textContent).toBe('F');
    title('檔案').click();
    expect(item('開啟').querySelector('.menu-shortcut')?.textContent).toBe('Ctrl+O');
  });

  it('builds the titles again in another language', () => {
    const relabelled = vi.fn(specs);
    bar = new MenuBar(root, relabelled, 'Menu');
    bar.relabel('Menu bar');
    expect(root.querySelector('[role="menubar"]')!.getAttribute('aria-label')).toBe('Menu bar');
    expect(relabelled).toHaveBeenCalledTimes(2);
  });

  it('reads the items again when the preparation finishes', async () => {
    title('檔案').click();
    key('ArrowDown');
    key('ArrowDown');
    recent = ['D:\\c.md'];
    await new Promise((r) => setTimeout(r, 0));
    expect(focused()).toContain('開啟最近的檔案');
    key('ArrowRight');
    expect(itemsOf(openMenus()[1]).map((el) => el.textContent)).toEqual(['D:\\c.md', '清除清單']);
  });
});
