// @vitest-environment jsdom
import { beforeEach, describe, expect, it } from 'vitest';
import { applyBackendResult, relabelDiagrams, renderFrontendDiagrams } from '../diagrams';
import { setLanguage } from '../i18n';
import { closeLightbox, fitView, installLightbox, keepInSight, zoomAt } from '../ui/lightbox';
import { createShell, type Shell } from '../ui/shell';

const SVG = '<svg id="m" viewBox="0 0 200 100" width="100%" style="max-width: 200px"><a href="#x"><text>hi</text></a></svg>';

let shell: Shell;
let box: HTMLElement;

const dialog = () => document.querySelector<HTMLDialogElement>('dialog.lightbox');
const click = (el: Element, x = 0, y = 0) =>
  el.dispatchEvent(new MouseEvent('click', { bubbles: true, composed: true, detail: 1, clientX: x, clientY: y }));
const key = (el: Element, k: string, init: KeyboardEventInit = {}) => {
  const event = new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...init });
  el.dispatchEvent(event);
  return event;
};
const drawing = () => dialog()!.querySelector('.lightbox-drawing')!.shadowRoot!.querySelector('svg')!;
const percent = () => dialog()!.querySelector('.lightbox-scale')!.textContent;
const press = (name: string) => dialog()!.querySelector<HTMLButtonElement>(`.lightbox-${name}`)!.click();

beforeEach(async () => {
  setLanguage('zh-TW');
  document.body.innerHTML = '<div id="app"></div>';
  shell = createShell(document.querySelector<HTMLElement>('#app')!);
  installLightbox(shell);
  const page = document.createElement('div');
  page.innerHTML = '<div class="diagram" data-lang="mermaid" data-state="pending"><pre class="diagram-src">x</pre></div>';
  shell.content.append(page);
  box = page.querySelector<HTMLElement>('.diagram')!;
  await renderFrontendDiagrams(page, 'light', { mermaid: async () => async (_src, el) => void (el.innerHTML = SVG) });
});

describe('opening', () => {
  it('shows a copy of a clicked diagram and leaves the page as it was', () => {
    const before = box.innerHTML;
    click(box.querySelector('svg')!);
    expect(drawing().querySelector('text')?.textContent).toBe('hi');
    expect(drawing().style.width).toBe('200px');
    expect(drawing().style.maxWidth).toBe('none');
    expect(box.innerHTML).toBe(before);
  });

  it('finds a drawing inside a shadow root', () => {
    const host = document.createElement('div');
    host.attachShadow({ mode: 'open' }).innerHTML = SVG;
    box.replaceChildren(host);
    click(host);
    expect(drawing().querySelector('text')?.textContent).toBe('hi');
  });

  it('leaves links, and a drag across a diagram, alone', () => {
    click(box.querySelector('a')!);
    expect(dialog()).toBeNull();
    box.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true, clientX: 0, clientY: 0 }));
    click(box, 50, 0);
    expect(dialog()).toBeNull();
  });

  it('opens nothing for a box that is not drawn', () => {
    box.dataset.state = 'error';
    click(box);
    expect(dialog()).toBeNull();
  });

  it('opens from the keyboard, and gives the focus back', () => {
    box.focus();
    expect(document.activeElement).toBe(box);
    expect(key(box, 'Enter').defaultPrevented).toBe(true);
    expect(dialog()).not.toBeNull();
    press('close');
    expect(dialog()).toBeNull();
    expect(document.activeElement).toBe(box);
  });

  it('closes from outside', () => {
    click(box);
    closeLightbox(shell);
    expect(dialog()).toBeNull();
  });
});

describe('images', () => {
  const add = (html: string, width = 400) => {
    box.insertAdjacentHTML('afterend', html);
    const img = shell.content.querySelector('img')!;
    // jsdom loads no images.
    Object.defineProperties(img, { naturalWidth: { value: width }, naturalHeight: { value: width / 2 } });
    img.dispatchEvent(new Event('load'));
    return img;
  };
  const shown = () => dialog()!.querySelector('.lightbox-drawing')!.shadowRoot!.querySelector('img')!;

  it('open at their own size when clicked, or on Enter', () => {
    const img = add('<p><img src="http://mdimg.localhost/1/ab/0" alt="cat" width="50"></p>');
    click(img);
    expect(shown().src).toBe(img.src);
    expect(shown().style.width).toBe('400px');
    expect(dialog()!.getAttribute('aria-label')).toBe('cat');
    press('close');
    img.focus();
    key(img, 'Enter');
    expect(dialog()).not.toBeNull();
    expect(document.activeElement).not.toBe(img);
  });

  it('stay links inside a link', () => {
    const img = add('<a href="#x"><img src="x.png"></a>');
    expect(img.hasAttribute('tabindex')).toBe(false);
    click(img);
    expect(dialog()).toBeNull();
  });

  it('do nothing while broken', () => {
    const img = add('<img src="x.png">', 0);
    expect(img.hasAttribute('tabindex')).toBe(false);
    click(img);
    expect(dialog()).toBeNull();
  });
});

describe('the box in the page', () => {
  it('can be reached and is named while drawn, and only then', () => {
    expect(box.tabIndex).toBe(0);
    expect(box.getAttribute('aria-label')).toContain('Mermaid');
    setLanguage('en');
    relabelDiagrams(shell.content);
    expect(box.getAttribute('aria-label')).toMatch(/enlarge/);
    box.dataset.id = 'dg-0';
    applyBackendResult(shell.content, 1, { version: 1, id: 'dg-0', error: { type: 'crashed' } });
    expect(box.hasAttribute('tabindex')).toBe(false);
    expect(box.hasAttribute('aria-label')).toBe(false);
    applyBackendResult(shell.content, 1, { version: 1, id: 'dg-0', svg: SVG });
    expect(box.tabIndex).toBe(0);
  });
});

describe('zooming and moving', () => {
  it('zooms with the buttons, the keys and the wheel', () => {
    click(box);
    const fitted = percent();
    press('in');
    const once = percent();
    expect(once).not.toBe(fitted);
    press('out');
    expect(percent()).toBe(fitted);
    const stage = dialog()!.querySelector('.lightbox-stage')!;
    key(stage, '+');
    expect(percent()).toBe(once);
    key(stage, '0');
    expect(percent()).toBe(fitted);
    const wheel = new WheelEvent('wheel', { deltaY: -100, bubbles: true, cancelable: true });
    stage.dispatchEvent(wheel);
    expect(wheel.defaultPrevented).toBe(true);
    expect(percent()).not.toBe(fitted);
  });

  it('leaves key combinations to the window', () => {
    click(box);
    expect(key(dialog()!, 'ArrowLeft', { altKey: true }).defaultPrevented).toBe(false);
    expect(key(dialog()!, '0', { ctrlKey: true }).defaultPrevented).toBe(false);
  });

  it('moves with a drag', () => {
    click(box);
    const stage = dialog()!.querySelector('.lightbox-stage')!;
    const host = dialog()!.querySelector<HTMLElement>('.lightbox-drawing')!;
    const before = host.style.transform;
    const send = (type: string, x: number) =>
      stage.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerId: 1, button: 0, clientX: x, clientY: 0 }));
    send('pointerdown', 0);
    send('pointermove', -20);
    const moved = host.style.transform;
    expect(moved).not.toBe(before);
    send('pointerup', -20);
    send('pointermove', -40);
    expect(host.style.transform).toBe(moved);
  });
});

describe('the view', () => {
  const size = { width: 200, height: 100 };
  const stage = { width: 1000, height: 1000 };

  it('fills the window with a drawing, large or small, below the bar', () => {
    expect(fitView({ width: 2000, height: 1000 }, { width: 1048, height: 1088 })).toEqual({ scale: 0.5, x: 24, y: 314 });
    expect(fitView(size, { width: 1048, height: 1088 })).toEqual({ scale: 5, x: 24, y: 314 });
  });

  it('keeps the point under the pointer in place', () => {
    const view = { scale: 1, x: 10, y: 20 };
    const next = zoomAt(view, 2, { x: 110, y: 70 });
    expect((110 - next.x) / next.scale).toBe(100);
    expect((70 - next.y) / next.scale).toBe(50);
  });

  it('never lets the drawing leave the window', () => {
    const lost = keepInSight({ scale: 1, x: 5000, y: -5000 }, size, stage);
    expect(lost.x).toBeLessThan(stage.width);
    expect(lost.y + size.height).toBeGreaterThan(0);
  });
});
