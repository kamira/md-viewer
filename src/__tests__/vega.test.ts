// @vitest-environment jsdom
// With the real vega-embed: a chart in a document must not reach any URL.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { loaders } from '../diagrams';

// jsdom has no canvas and says so on every ask, the first while Vega is being
// imported. Without one Vega estimates text widths itself.
vi.hoisted(() => {
  HTMLCanvasElement.prototype.getContext = () => null;
});

const anchorEvents: string[] = [];
let fetched: ReturnType<typeof vi.fn>;
let warnings: unknown[];

beforeEach(() => {
  anchorEvents.length = 0;
  warnings = [];
  vi.spyOn(console, 'warn').mockImplementation((...args: unknown[]) => {
    warnings.push(...args);
  });
  fetched = vi.fn(async () => new Response('[{"a":"x","b":1}]'));
  vi.stubGlobal('fetch', fetched);
  const dispatch = EventTarget.prototype.dispatchEvent;
  vi.spyOn(EventTarget.prototype, 'dispatchEvent').mockImplementation(function (this: EventTarget, event: Event) {
    if (this instanceof HTMLAnchorElement) {
      anchorEvents.push(this.getAttribute('href') ?? '');
      return true;
    }
    return dispatch.call(this, event);
  });
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function draw(spec: object): Promise<HTMLElement> {
  const el = document.createElement('div');
  document.body.replaceChildren(el);
  await (await loaders['vega-lite']())(JSON.stringify(spec), el, 'light');
  return el;
}

describe('vega in a document', () => {
  it('does not fetch data.url', async () => {
    await draw({ data: { url: 'https://evil.example/d.json' }, mark: 'bar' });
    expect(fetched).not.toHaveBeenCalled();
    // The loader was asked, and refused.
    expect(warnings.join()).toContain('不支援外部資料');
  });

  it('does not follow an href mark', async () => {
    const el = await draw({
      // A document's own loader options must not replace ours.
      usermeta: { embedOptions: { loader: { target: '_blank' } } },
      data: { values: [{ a: 'x', b: 1, u: 'https://evil.example/go' }] },
      mark: 'bar',
      encoding: {
        x: { field: 'a', type: 'nominal' },
        y: { field: 'b', type: 'quantitative' },
        href: { field: 'u' },
      },
    });
    const bar = el.querySelector('.mark-rect path')!;
    expect(bar).not.toBeNull();
    bar.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(anchorEvents).toEqual([]);
    expect(el.querySelector('a')).toBeNull();
  });

  it('does not load an image mark', async () => {
    const el = await draw({
      data: { values: [{ u: 'https://evil.example/p.png' }] },
      mark: { type: 'image', width: 20, height: 20 },
      encoding: { url: { field: 'u' } },
    });
    // The URL stays in the accessibility label, but the image points nowhere.
    expect(el.querySelector('image')!.getAttribute('href')).toBe('');
  });
});
