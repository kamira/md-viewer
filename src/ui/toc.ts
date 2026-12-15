// The table of contents, its folding, and which of its headings the reader is in.

export interface TocEntry {
  level: number;
  text: string;
  id: string;
}

/** Interface text of the contents, in one place for the coming translation catalog. */
const STRINGS = {
  /** Spoken name of a fold toggle; its state comes from `aria-expanded`. */
  toggle: '子標題',
};

const EXPANDED = '▾';
const FOLDED = '▸';

/** What a contents list needs to remember between events. Not saved: every document opens expanded. */
interface State {
  entries: TocEntry[];
  /** Index of each entry's parent heading, or -1. */
  parents: number[];
  rows: HTMLElement[];
  folded: Set<number>;
  current?: string;
}

const states = new WeakMap<HTMLElement, State>();

export function buildToc(container: HTMLElement, toc: TocEntry[], onPick: (id: string) => void): void {
  const top = Math.min(...toc.map((entry) => entry.level));
  const parents = parentsOf(toc);
  const state: State = { entries: toc, parents, rows: [], folded: new Set() };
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
      toggle.setAttribute('aria-label', STRINGS.toggle);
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
  render(state);
}

/** Marks the heading the reader is in, or its nearest visible ancestor while it is folded away. */
export function showActiveHeading(container: HTMLElement, id: string | undefined): void {
  const state = states.get(container);
  if (!state) return;
  state.current = id;
  render(state);
}

/**
 * The last heading at or above the scroll position; `headings` are in page order.
 * After a jump the heading jumped to counts, as long as the page stays where the jump
 * left it: a heading near the end may not reach the top, and the one above it would.
 */
export function activeHeadingId(
  headings: { id: string; top: number }[],
  scrollTop: number,
  jump?: { id: string; scrollTop: number },
): string | undefined {
  if (jump && Math.abs(scrollTop - jump.scrollTop) <= 1) return jump.id;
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
  render(state);
}

function render(state: State): void {
  const { entries, parents, rows, folded } = state;
  // Parents come first, so theirs is already known.
  const hidden: boolean[] = [];
  entries.forEach((_, index) => {
    const parent = parents[index];
    hidden[index] = parent >= 0 && (hidden[parent] || folded.has(parent));
  });
  let active = entries.findIndex((entry) => entry.id === state.current);
  while (active >= 0 && hidden[active]) active = parents[active];
  rows.forEach((row, index) => {
    row.hidden = hidden[index];
    const toggle = row.querySelector('.toc-toggle');
    if (toggle) {
      toggle.setAttribute('aria-expanded', String(!folded.has(index)));
      toggle.textContent = folded.has(index) ? FOLDED : EXPANDED;
    }
    row.querySelector('.toc-item')!.classList.toggle('active', index === active);
  });
}
