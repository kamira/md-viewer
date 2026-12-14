// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { classifyHref, History, installLinkHandler, isExecutable } from '../nav';

describe('History', () => {
  const entry = (path: string) => ({ path, scrollY: 0 });

  it('goes back and forward in order', () => {
    const h = new History();
    expect([h.canBack(), h.canForward(), h.back(), h.forward()]).toEqual([false, false, undefined, undefined]);
    h.push(entry('a'));
    expect(h.canBack()).toBe(false);
    h.push(entry('b'));
    h.push({ path: 'c', fragment: 'f', scrollY: 0 });
    expect(h.back()?.path).toBe('b');
    expect(h.back()?.path).toBe('a');
    expect(h.back()).toBeUndefined();
    expect(h.forward()?.path).toBe('b');
    expect(h.forward()).toEqual({ path: 'c', fragment: 'f', scrollY: 0 });
    expect(h.canForward()).toBe(false);
  });

  it('forgets the forward entries on push', () => {
    const h = new History();
    h.push(entry('a'));
    h.push(entry('b'));
    h.back();
    h.push(entry('c'));
    expect(h.canForward()).toBe(false);
    expect(h.back()?.path).toBe('a');
    expect(h.forward()?.path).toBe('c');
  });

  it('brings the updated scroll position back', () => {
    const h = new History();
    h.updateScroll(5);
    h.push(entry('a'));
    h.updateScroll(120);
    h.push(entry('b'));
    h.updateScroll(40);
    expect(h.back()?.scrollY).toBe(120);
    expect(h.forward()?.scrollY).toBe(40);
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

describe('isExecutable', () => {
  const listed = '.exe .bat .cmd .com .ps1 .psm1 .vbs .vbe .js .jse .wsf .wsh .msi .msp .lnk .scr .hta .cpl .reg .jar .appx .msix';

  it.each(listed.split(' '))('refuses %s in any case', (ext) => {
    expect(isExecutable(`D:\\我的 文件\\a${ext}`)).toBe(true);
    expect(isExecutable(`/x/A${ext.toUpperCase()}`)).toBe(true);
  });

  it('sees through what Windows ignores in a name', () => {
    for (const path of ['a.exe.', 'a.exe ', 'a.exe. .', 'a.exe::$DATA', 'a.txt:b.exe', 'C:\\d\\.bat']) {
      expect(isExecutable(path), path).toBe(true);
    }
  });

  it('lets other files through', () => {
    for (const path of ['C:\\d\\a.txt', 'a.png', 'exe', 'C:\\x.exe\\readme', 'a.json']) {
      expect(isExecutable(path), path).toBe(false);
    }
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
