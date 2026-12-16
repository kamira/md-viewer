import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  catalogs,
  diagramErrorText,
  errorText,
  language,
  onLanguageChange,
  resolveLanguage,
  setLanguage,
  t,
  type MessageId,
} from '../i18n';

const placeholders = (text: string) => [...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();

afterEach(() => setLanguage('zh-TW'));

describe('catalog', () => {
  it('every language has every message, with the same placeholders', () => {
    const ids = Object.keys(catalogs['zh-TW']) as MessageId[];
    expect(ids.length).toBeGreaterThan(50);
    for (const lang of ['zh-TW', 'en'] as const) {
      expect(Object.keys(catalogs[lang]).sort()).toEqual([...ids].sort());
      for (const id of ids) {
        expect(catalogs[lang][id].trim(), `${lang}.${id}`).not.toBe('');
        expect(placeholders(catalogs[lang][id]), `${lang}.${id}`).toEqual(placeholders(catalogs['zh-TW'][id]));
      }
    }
  });

  it('English has no Chinese in it, apart from the name of the Chinese language', () => {
    for (const [id, text] of Object.entries(catalogs.en)) {
      if (id === 'langZh') continue;
      expect(text, id).not.toMatch(/[\u4e00-\u9fff]/);
    }
  });
});

describe('language', () => {
  it('follows the system: Chinese for zh*, English otherwise', () => {
    expect(resolveLanguage('system', 'zh-TW')).toBe('zh-TW');
    expect(resolveLanguage('system', 'zh-HK')).toBe('zh-TW');
    expect(resolveLanguage('system', 'zh')).toBe('zh-TW');
    expect(resolveLanguage('system', 'en-US')).toBe('en');
    expect(resolveLanguage('system', 'ja-JP')).toBe('en');
    expect(resolveLanguage('system', '')).toBe('en');
  });

  it('takes a language chosen, and treats anything unknown as the system', () => {
    expect(resolveLanguage('en', 'zh-TW')).toBe('en');
    expect(resolveLanguage('zh-TW', 'en-US')).toBe('zh-TW');
    expect(resolveLanguage('fr', 'zh-TW')).toBe('zh-TW');
    expect(resolveLanguage(3, 'en-GB')).toBe('en');
    expect(resolveLanguage(undefined, 'en-GB')).toBe('en');
  });

  it('fills placeholders and switches at once, telling whoever listens', () => {
    const heard = vi.fn();
    onLanguageChange(heard);
    expect(t('closeTab', { name: 'a.md' })).toBe('關閉 a.md');
    setLanguage('en');
    expect(language()).toBe('en');
    expect(t('closeTab', { name: 'a.md' })).toBe('Close a.md');
    expect(heard).toHaveBeenCalledTimes(1);
    setLanguage('en');
    expect(heard).toHaveBeenCalledTimes(1);
  });
});

describe('errors', () => {
  it('puts a backend code into words, with its values and the system detail after it', () => {
    expect(errorText({ code: 'notFound', path: 'D:\\a.md' })).toBe('找不到 D:\\a.md');
    expect(errorText({ code: 'cannotRead', detail: 'Access is denied.' })).toBe('無法讀取此檔案：Access is denied.');
    setLanguage('en');
    expect(errorText({ code: 'cannotRead', detail: 'Access is denied.' })).toBe('Cannot read this file: Access is denied.');
    expect(errorText({ code: 'pdfOnly' })).toBe('Only .pdf files can be exported');
  });

  it('shows text as it is, and something general for what it does not know', () => {
    expect(errorText('plain')).toBe('plain');
    expect(errorText(new Error('boom'))).toBe('boom');
    expect(errorText({ code: 'whatever' })).toBe('發生錯誤');
    // Names every object has are not codes.
    for (const code of ['toString', 'constructor', '__proto__']) expect(errorText({ code }), code).toBe('發生錯誤');
    expect(errorText({ code: 'whatever', detail: 'x' })).toBe('發生錯誤：x');
  });

  it('describes diagram errors, with the install hint for a missing tool', () => {
    expect(diagramErrorText('D2', { type: 'missingTool', tool: 'd2' })).toEqual([
      'D2 圖無法顯示：找不到 d2',
      '請從 d2lang.com 安裝 d2，或在設定檔的 tools.d2 指定路徑。',
    ]);
    expect(diagramErrorText('D2', { type: 'exitCode', code: 3 })).toEqual(['D2 圖繪製失敗', '工具結束碼 3']);
    setLanguage('en');
    expect(diagramErrorText('TikZ', { type: 'timeout', secs: 15 })).toEqual(['TikZ diagram timed out (15 s)', '']);
    expect(diagramErrorText('TikZ', { type: 'tikzRefused', token: '\\input' })).toEqual([
      'TikZ diagram failed',
      'The TikZ source uses a command that is not allowed: \\input',
    ]);
    expect(diagramErrorText('PlantUML', { type: 'failed', detail: 'syntax error' })).toEqual([
      'PlantUML diagram failed',
      'syntax error',
    ]);
  });
});
