// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { activeHeadingId, buildToc } from '../ui/toc';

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
    expect(parseFloat(items[1].style.paddingLeft)).toBeGreaterThan(parseFloat(items[0].style.paddingLeft));
    items[1].click();
    expect(picked).toEqual(['y']);
  });

  it('is empty for a document without headings', () => {
    const container = document.createElement('nav');
    buildToc(container, [], () => {});
    expect(container.children.length).toBe(0);
  });
});
