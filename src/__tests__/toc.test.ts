// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { activeHeadingId, buildToc, jumpHolds, showActiveHeading, type TocEntry } from '../ui/toc';

const headings = [
  { id: 'a', top: 100 },
  { id: 'b', top: 300 },
  { id: 'c', top: 500 },
];

describe('activeHeadingId', () => {
  it('is nothing before the first heading', () => {
    expect(activeHeadingId(headings, 0)).toBeUndefined();
    expect(activeHeadingId(headings, 91)).toBeUndefined();
    expect(activeHeadingId([], 0)).toBeUndefined();
  });

  it('is the last heading whose top is at most 8px below the scroll position', () => {
    expect(activeHeadingId(headings, 92)).toBe('a');
    expect(activeHeadingId(headings, 291)).toBe('a');
    expect(activeHeadingId(headings, 292)).toBe('b');
    expect(activeHeadingId(headings, 9999)).toBe('c');
  });

  // v0.1.0 acceptance: a jump to a section near the end showed the section before it,
  // because the page cannot scroll that heading up to the top.
  // A jump to c left the page at 400, c 100px below the top.
  const jump = { id: 'c', offset: 100 };

  it('is the heading jumped to while it stays where the jump put it on screen', () => {
    expect(activeHeadingId(headings, 400, jump)).toBe('c');
    expect(activeHeadingId(headings, 400.5, jump)).toBe('c');
    // Content grew above c and the browser kept the page still.
    const grown = headings.map((h) => ({ ...h, top: h.top + 300 }));
    expect(activeHeadingId(grown, 700, jump)).toBe('c');
    expect(jumpHolds(grown, 700, jump)).toBe(true);
  });

  it('follows the scroll position again once the reader scrolls', () => {
    expect(jumpHolds(headings, 380, jump)).toBe(false);
    expect(activeHeadingId(headings, 380, jump)).toBe('b');
    expect(activeHeadingId(headings, 50, jump)).toBeUndefined();
    expect(jumpHolds(headings.slice(0, 2), 400, jump)).toBe(false);
  });
});

describe('buildToc', () => {
  it('lists the headings indented by level and reports a pick', () => {
    const container = document.createElement('nav');
    container.textContent = 'old';
    const picked: string[] = [];
    buildToc(
      container,
      [
        { level: 2, text: '<b>系統</b>', id: 'x' },
        { level: 3, text: '資料流', id: 'y' },
      ],
      (id) => picked.push(id),
    );
    const items = [...container.querySelectorAll<HTMLElement>('.toc-item')];
    expect(items.map((i) => i.textContent)).toEqual(['<b>系統</b>', '資料流']);
    expect(parseFloat(rowOf(items[1]).style.paddingLeft)).toBeGreaterThan(parseFloat(rowOf(items[0]).style.paddingLeft));
    items[1].click();
    expect(picked).toEqual(['y']);
  });

  it('is empty for a document without headings', () => {
    const container = document.createElement('nav');
    buildToc(container, [], () => {});
    expect(container.children.length).toBe(0);
  });
});

// a
//   b
//     c
//     d
//   e
// f
//       g (skips levels: still under f)
//   h
const outline: TocEntry[] = [
  { level: 1, text: 'a', id: 'a' },
  { level: 2, text: 'b', id: 'b' },
  { level: 3, text: 'c', id: 'c' },
  { level: 3, text: 'd', id: 'd' },
  { level: 2, text: 'e', id: 'e' },
  { level: 1, text: 'f', id: 'f' },
  { level: 4, text: 'g', id: 'g' },
  { level: 2, text: 'h', id: 'h' },
];

function rowOf(item: Element): HTMLElement {
  return item.closest<HTMLElement>('.toc-row')!;
}

function contents(entries = outline, picked: string[] = []) {
  const container = document.createElement('nav');
  document.body.replaceChildren(container);
  buildToc(container, entries, (id) => picked.push(id));
  const item = (id: string) => container.querySelector<HTMLElement>(`.toc-item[data-id="${id}"]`)!;
  const toggle = (id: string) => rowOf(item(id)).querySelector<HTMLElement>('.toc-toggle');
  const shown = () =>
    [...container.querySelectorAll<HTMLElement>('.toc-item')].filter((i) => !rowOf(i).hidden).map((i) => i.dataset.id);
  const active = () => [...container.querySelectorAll<HTMLElement>('.toc-item.active')].map((i) => i.dataset.id);
  const press = (id: string, key: string, init: KeyboardEventInit = {}) => {
    const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init });
    item(id).focus();
    item(id).dispatchEvent(event);
    return event;
  };
  return { container, item, toggle, shown, active, press };
}

describe('folding the contents', () => {
  it('gives a toggle only to headings with deeper headings under them, all expanded', () => {
    const { toggle, shown } = contents();
    expect(['a', 'b', 'f'].map((id) => toggle(id)?.getAttribute('aria-expanded'))).toEqual(['true', 'true', 'true']);
    expect(['c', 'd', 'e', 'g', 'h'].map(toggle)).toEqual([null, null, null, null, null]);
    expect(toggle('a')!.textContent).toBe('▾');
    expect(shown()).toEqual(['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h']);
  });

  it('hides every deeper heading up to the next one of the same or higher level', () => {
    const { toggle, shown } = contents();
    toggle('b')!.click();
    expect(shown()).toEqual(['a', 'b', 'e', 'f', 'g', 'h']);
    expect(toggle('b')!.getAttribute('aria-expanded')).toBe('false');
    expect(toggle('b')!.textContent).toBe('▸');
    toggle('f')!.click();
    expect(shown()).toEqual(['a', 'b', 'e', 'f']);
    toggle('b')!.click();
    expect(shown()).toEqual(['a', 'b', 'c', 'd', 'e', 'f']);
  });

  it('keeps an inner fold when an outer one opens again', () => {
    const { toggle, shown } = contents();
    toggle('b')!.click();
    toggle('a')!.click();
    expect(shown()).toEqual(['a', 'f', 'g', 'h']);
    toggle('a')!.click();
    expect(shown()).toEqual(['a', 'b', 'e', 'f', 'g', 'h']);
  });

  it('tells screen readers the fold state on the item that takes the keys, and names each toggle', () => {
    const { item, toggle } = contents();
    expect(item('b').getAttribute('aria-expanded')).toBe('true');
    expect(item('c').hasAttribute('aria-expanded')).toBe(false);
    toggle('b')!.click();
    expect(item('b').getAttribute('aria-expanded')).toBe('false');
    expect(toggle('b')!.getAttribute('aria-label')).toContain('b');
    expect(toggle('a')!.getAttribute('aria-label')).not.toBe(toggle('b')!.getAttribute('aria-label'));
  });

  it('moves focus to the folded heading when its toggle hides the focused item', () => {
    const { item, toggle } = contents();
    item('c').focus();
    toggle('a')!.click();
    expect(document.activeElement).toBe(item('a'));
    toggle('a')!.click();
    item('e').focus();
    toggle('f')!.click();
    expect(document.activeElement).toBe(item('e'));
  });

  it('does not jump when the toggle is clicked', () => {
    const picked: string[] = [];
    const { toggle } = contents(outline, picked);
    toggle('a')!.click();
    expect(picked).toEqual([]);
  });

  it('folds with ← and unfolds with → on a focused item', () => {
    const { press, shown, toggle } = contents();
    expect(press('b', 'ArrowLeft').defaultPrevented).toBe(true);
    expect(shown()).toEqual(['a', 'b', 'e', 'f', 'g', 'h']);
    expect(toggle('b')!.getAttribute('aria-expanded')).toBe('false');
    press('b', 'ArrowRight');
    expect(shown()).toEqual(['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h']);
    expect(toggle('b')!.getAttribute('aria-expanded')).toBe('true');
  });

  it('leaves Alt+← and Alt+→ to history, and keys on leaves alone', () => {
    const { press, shown } = contents();
    expect(press('b', 'ArrowLeft', { altKey: true }).defaultPrevented).toBe(false);
    expect(press('c', 'ArrowLeft').defaultPrevented).toBe(false);
    expect(shown()).toEqual(['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h']);
  });

  it('starts expanded again for every document', () => {
    const { container, toggle, shown } = contents();
    toggle('a')!.click();
    buildToc(container, outline, () => {});
    expect(shown()).toEqual(['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h']);
  });
});

describe('showActiveHeading', () => {
  it('marks the current heading', () => {
    const { container, active } = contents();
    showActiveHeading(container, 'd');
    expect(active()).toEqual(['d']);
    showActiveHeading(container, undefined);
    expect(active()).toEqual([]);
  });

  it('moves to the nearest visible ancestor while the current heading is folded away, and back', () => {
    const { container, toggle, active } = contents();
    showActiveHeading(container, 'd');
    toggle('b')!.click();
    expect(active()).toEqual(['b']);
    toggle('a')!.click();
    expect(active()).toEqual(['a']);
    toggle('a')!.click();
    expect(active()).toEqual(['b']);
    toggle('b')!.click();
    expect(active()).toEqual(['d']);
  });

  it('finds the ancestor when the heading is already folded away', () => {
    const { container, toggle, active } = contents();
    toggle('f')!.click();
    showActiveHeading(container, 'g');
    expect(active()).toEqual(['f']);
  });
});
