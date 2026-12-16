import { describe, expect, it } from 'vitest';
import { pathLabel, shortenFolder } from '../ui/pathLabel';

const deep =
  'C:\\Users\\weiss\\AppData\\Local\\Claude-Data\\claude_pzs8sxrjxfjjc\\scratch-workspaces\\e5fd91f1\\scratch-2026-12-14-e9b95e\\md-viewer';

describe('pathLabel', () => {
  it('keeps the file name of a long path and shortens its folder in the middle', () => {
    const { name, folder } = pathLabel(`${deep}\\README.md`);
    expect(name).toBe('README.md');
    expect(folder.length).toBeLessThanOrEqual(48);
    expect(folder.startsWith('C:\\…\\')).toBe(true);
    expect(folder.endsWith('\\md-viewer')).toBe(true);
  });

  it('leaves a short path whole', () => {
    expect(pathLabel('D:\\docs\\a.md')).toEqual({ name: 'a.md', folder: 'D:\\docs' });
    expect(pathLabel('/home/me/notes.md')).toEqual({ name: 'notes.md', folder: '/home/me' });
    expect(pathLabel('a.md')).toEqual({ name: 'a.md', folder: '' });
  });

  it('tells apart two files in the same deep folder', () => {
    const a = pathLabel(`${deep}\\README.md`);
    const b = pathLabel(`${deep}\\CHANGELOG.md`);
    expect(a.name).not.toBe(b.name);
    expect(a.folder).toBe(b.folder);
  });

  it('keeps the end of a last folder too long for any room', () => {
    const folder = shortenFolder(`C:\\${'x'.repeat(30)}y`, 10);
    expect(folder).toBe('…xxxxxxxxy');
  });

  it('shortens forward-slash folders with forward slashes', () => {
    expect(shortenFolder('/a/bbbbbbbbbb/cccccccccc/d', 12)).toBe('/…/d');
  });
});
