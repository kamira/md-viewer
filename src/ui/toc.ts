// The table of contents, its folding, and which of its headings the reader is in.

import { t } from '../i18n';

export interface TocEntry {
  level: number;
  text: string;
  id: string;
}

/** Spoken name of a fold toggle; its state comes from `aria-expanded`. */
const toggleLabel = (heading: string) => t('tocToggle', { heading });

const EXPANDED = '▾';
const FOLDED = '▸';

/** What a contents list needs to remember between events. Not saved: every document opens expanded. */
interface State {
  entries: TocEntry[];
  /** Index of each entry's parent heading, or -1. */
  parents: number[];
  rows: HTMLElement[];
  folded: Set<number>;
  /** Folded away, by index. */
  hidden: boolean[];
  current?: string;
  /** Index of the item marked active, or -1. */
  shown?: number;
}

const states = new WeakMap<HTMLElement, State>();

export function buildToc(container: HTMLElement, toc: TocEntry[], onPick: (id: string) => void): void {
  const top = Math.min(...toc.map((entry) => entry.level));
  const parents = parentsOf(toc);
  const state: State = { entries: toc, parents, rows: [], folded: new Set(), hidden: [] };
  states.set(container, state);
  state.rows = toc.map((entry, index) => {
    const row = document.createElement('div');
    row.className = 'toc-row';
    row.style.paddingLeft = `${(entry.level - top) * 14}px`;
    const hasChildren = parents[index + 1] === index;
    if (hasChildren) {
      const toggle = document.createElement('button');
      toggle.type = 'button';
      toggle.className = 'toc-toggle';
      // ← and → on the item do the same from the keyboard.
      toggle.tabIndex = -1;
      toggle.setAttribute('aria-label', toggleLabel(entry.text));
      toggle.addEventListener('click', () => setFolded(container, index, !state.folded.has(index)));
      row.append(toggle);
    }
    // Buttons, not links: there is nothing to navigate.
    const item = document.createElement('button');
    item.type = 'button';
    item.className = 'toc-item';
    item.dataset.id = entry.id;
    item.textContent = entry.text;
    item.title = entry.text;
    item.addEventListener('click', () => onPick(entry.id));
    if (hasChildren) {
      item.addEventListener('keydown', (event) => {
        if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
        if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
        event.preventDefault();
        setFolded(container, index, event.key === 'ArrowLeft');
      });
    }
    row.append(item);
    return row;
  });
  container.replaceChildren(...state.rows);
  renderFolds(state);
}

/** Names the fold toggles again, in the interface language. */
export function relabelToc(container: HTMLElement): void {
  const state = states.get(container);
  state?.rows.forEach((row, index) =>
    row.querySelector('.toc-toggle')?.setAttribute('aria-label', toggleLabel(state.entries[index].text)),
  );
}

/** Marks the heading the reader is in, or its nearest visible ancestor while it is folded away. */
export function showActiveHeading(container: HTMLElement, id: string | undefined): void {
  const state = states.get(container);
  if (!state) return;
  if (id === state.current) return;
  state.current = id;
  renderActive(state);
}

type Heading = { id: string; top: number };

/** A heading jumped to, and how far below the top of the visible page that put it. */
export interface Jump {
  id: string;
  offset: number;
}

/**
 * Whether the heading jumped to is still where the jump put it on screen. Content drawn in
 * above it does not move it (the browser keeps the page still); the reader scrolling does.
 */
export function jumpHolds(headings: Heading[], scrollTop: number, jump: Jump): boolean {
  const heading = headings.find((h) => h.id === jump.id);
  return heading !== undefined && Math.abs(heading.top - scrollTop - jump.offset) <= 1;
}

/**
 * The last heading at or above the scroll position; `headings` are in page order, `top`
 * measured from the start of the page. While a jump holds, the heading jumped to counts:
 * one near the end may not reach the top, and the one above it would.
 */
export function activeHeadingId(headings: Heading[], scrollTop: number, jump?: Jump): string | undefined {
  if (jump && jumpHolds(headings, scrollTop, jump)) return jump.id;
  let active: string | undefined;
  for (const heading of headings) if (heading.top <= scrollTop + 8) active = heading.id;
  return active;
}

/** A heading's parent is the nearest heading above it with a lower level. */
function parentsOf(toc: TocEntry[]): number[] {
  const stack: number[] = [];
  return toc.map((entry, index) => {
    while (stack.length && toc[stack[stack.length - 1]].level >= entry.level) stack.pop();
    const parent = stack.length ? stack[stack.length - 1] : -1;
    stack.push(index);
    return parent;
  });
}

function setFolded(container: HTMLElement, index: number, folded: boolean): void {
  const state = states.get(container);
  if (!state) return;
  if (folded) state.folded.add(index);
  else state.folded.delete(index);
  const focused = state.rows.findIndex((row) => row.contains(document.activeElement));
  renderFolds(state);
  // A mouse fold can hide the item that has focus; keep focus in the contents.
  if (focused >= 0 && state.rows[focused].hidden) itemOf(state.rows[index]).focus();
}

function itemOf(row: HTMLElement): HTMLElement {
  return row.querySelector<HTMLElement>('.toc-item')!;
}

function renderFolds(state: State): void {
  const { entries, parents, rows, folded } = state;
  // Parents come first, so theirs is already known.
  const hidden: boolean[] = [];
  entries.forEach((_, index) => {
    const parent = parents[index];
    hidden[index] = parent >= 0 && (hidden[parent] || folded.has(parent));
  });
  state.hidden = hidden;
  rows.forEach((row, index) => {
    row.hidden = hidden[index];
    const toggle = row.querySelector('.toc-toggle');
    if (toggle) {
      const expanded = String(!folded.has(index));
      toggle.setAttribute('aria-expanded', expanded);
      // On the item too: it is the one that takes focus and ← / →.
      itemOf(row).setAttribute('aria-expanded', expanded);
      toggle.textContent = folded.has(index) ? FOLDED : EXPANDED;
    }
  });
  renderActive(state);
}

/** Runs on every scroll, so it touches only the items whose mark changes. */
function renderActive(state: State): void {
  const { entries, parents, rows, hidden } = state;
  let active = entries.findIndex((entry) => entry.id === state.current);
  while (active >= 0 && hidden[active]) active = parents[active];
  if (active === state.shown) return;
  if (state.shown !== undefined && state.shown >= 0) itemOf(rows[state.shown]).classList.remove('active');
  if (active >= 0) itemOf(rows[active]).classList.add('active');
  state.shown = active;
}
