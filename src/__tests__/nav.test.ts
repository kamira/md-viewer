// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { classifyHref, History, installLinkHandler } from '../nav';

describe('History', () => {
  const at = (fragment: string) => ({ fragment, scrollY: 0 });

  it('goes back and forward in order', () => {
    const h = new History();
    expect([h.canBack(), h.canForward(), h.back(), h.forward(), h.current()]).toEqual([
      false,
      false,
      undefined,
      undefined,
      undefined,
    ]);
    h.push({ scrollY: 0 });
    expect(h.canBack()).toBe(false);
    h.push(at('b'));
    h.push({ fragment: 'c', scrollY: 7 });
    expect(h.back()?.fragment).toBe('b');
    expect(h.back()).toEqual({ scrollY: 0 });
    expect(h.back()).toBeUndefined();
    expect(h.forward()?.fragment).toBe('b');
    expect(h.forward()).toEqual({ fragment: 'c', scrollY: 7 });
    expect(h.canForward()).toBe(false);
  });

  it('forgets the forward entries on push', () => {
    const h = new History();
    h.push(at('a'));
    h.push(at('b'));
    h.back();
    h.push(at('c'));
    expect(h.canForward()).toBe(false);
    expect(h.back()?.fragment).toBe('a');
    expect(h.forward()?.fragment).toBe('c');
  });

  it('lets the current entry be changed in place, and hands out copies', () => {
    const h = new History();
    h.push(at('a'));
    h.current()!.scrollY = 120;
    h.push(at('b'));
    h.back()!.scrollY = 999;
    expect(h.current()).toEqual({ fragment: 'a', scrollY: 120 });
  });

  it('starts over with one entry on reset', () => {
    const h = new History();
    h.push(at('a'));
    h.push(at('b'));
    h.reset({ scrollY: 0 });
    expect([h.canBack(), h.canForward(), h.current()]).toEqual([false, false, { scrollY: 0 }]);
  });
});

describe('classifyHref', () => {
  it.each([
    ['#a', 'fragment'],
    ['https://x', 'external'],
    ['HTTP://x', 'external'],
    ['mailto:a', 'external'],
    ['//host/share', 'external'],
    ['../b.md#c', 'local'],
    ['img/x.png', 'local'],
    ['file:///c:/a.exe', 'local'],
    ['javascript:alert(1)', 'local'],
  ])('%s is %s', (href, kind) => {
    expect(classifyHref(href)).toBe(kind);
  });
});

describe('installLinkHandler', () => {
  const followed: string[] = [];
  installLinkHandler(document, (href) => followed.push(href));

  function click(html: string, selector: string, type = 'click', button = 0) {
    followed.length = 0;
    document.body.innerHTML = html;
    const event = new MouseEvent(type, { bubbles: true, cancelable: true, composed: true, button });
    document.querySelector(selector)!.dispatchEvent(event);
    return event.defaultPrevented;
  }

  it('takes over a link and the elements inside it', () => {
    expect(click('<a href="b.md"><em>x</em></a>', 'em')).toBe(true);
    expect(followed).toEqual(['b.md']);
  });

  it('takes over SVG links, with href or xlink:href', () => {
    expect(click('<svg><a href="https://x"><text>t</text></a></svg>', 'text')).toBe(true);
    expect(followed).toEqual(['https://x']);
    const xlink = '<svg xmlns:xlink="http://www.w3.org/1999/xlink"><a xlink:href="#n"><text>t</text></a></svg>';
    expect(click(xlink, 'text')).toBe(true);
    expect(followed).toEqual(['#n']);
  });

  it('runs before a handler that stops the event', () => {
    document.body.addEventListener('click', (e) => e.stopPropagation(), { once: true });
    expect(click('<a href="a.md">x</a>', 'a')).toBe(true);
    expect(followed).toEqual(['a.md']);
  });

  it('never lets a link act on its own', () => {
    expect(click('<a href="">x</a>', 'a')).toBe(true);
    expect(click('<a href="https://x">x</a>', 'a', 'auxclick', 1)).toBe(true);
    expect(click('<a href="https://x">x</a>', 'a', 'contextmenu', 2)).toBe(true);
    expect(followed).toEqual([]);
  });

  it('leaves everything else alone', () => {
    expect(click('<a name="x">x</a>', 'a')).toBe(false);
    expect(click('<p>x</p>', 'p')).toBe(false);
    expect(click('<p>x</p>', 'p', 'contextmenu', 2)).toBe(false);
    expect(followed).toEqual([]);
  });
});
