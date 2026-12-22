// The interface languages. Every interface string is a message here, by id,
// with `{name}` placeholders; the document's own text is never translated.
// `en` is typed by the ids of `zhTW`, so a message missing from it fails the
// type check. A third language is one more such catalog.

import type { DiagramError } from './diagrams';

const zhTW = {
  // Toolbar.
  back: '上一頁',
  backTitle: '上一頁 (Alt+←)',
  forward: '下一頁',
  forwardTitle: '下一頁 (Alt+→)',
  toc: '目錄',
  theme: '主題：{name}',
  themeSystem: '跟隨系統',
  themeLight: '淺色',
  themeDark: '深色',
  print: '列印',
  printTitle: '列印 (Ctrl+P)',
  exportPdf: '匯出 PDF',
  exportTitle: '匯出 PDF (Ctrl+Shift+E)',

  // Tabs and contents.
  tabs: '分頁',
  closeTab: '關閉 {name}',
  tocToggle: '「{heading}」的子標題',

  // Status bar.
  words: '{n} 字',
  refreshedAt: '已於 {time} 自動重新整理',
  revealed: '已在資料夾中顯示：{name}',
  diagramsDone: '圖表 {done}/{total} 完成',

  // Empty screen and notices.
  emptyHint: '拖放 .md 檔到這裡，或按 Ctrl+O 開啟',
  emptyRecent: '最近的檔案',
  onlyMarkdown: '只能開啟 .md 或 .markdown 檔案',
  linkMissing: '找不到 {path}',
  recentMissing: '找不到 {path}，已從最近的檔案移除',

  // Printing and exporting.
  waitDiagrams: '等待 {n} 張圖表完成…',
  outputNow: '不等了，直接輸出',
  cancel: '取消',
  printOutdated: '畫面上的文件已變更，未列印',
  exported: '已匯出 {name}',
  openFile: '開啟',
  revealInFolder: '顯示於資料夾',

  // Diagrams.
  showSource: '顯示原始碼',
  diagramDrawing: '{name} 圖繪製中…',
  diagramMissingTool: '{name} 圖無法顯示：找不到 {tool}',
  diagramTimeout: '{name} 圖繪製逾時（{secs} 秒）',
  diagramFailed: '{name} 圖繪製失敗',
  openSettings: '開啟設定檔',
  hintJava: '請安裝 Java 並下載 plantuml.jar，再到「設定」指定路徑。',
  hintPlantumlJar: '請下載 plantuml.jar，並在設定檔的 tools.plantuml_jar 指定路徑，或設定環境變數 PLANTUML_JAR。',
  hintD2: '請從 d2lang.com 安裝 d2，或在設定檔的 tools.d2 指定路徑。',
  hintTex: '請安裝 TeX Live 或 MiKTeX（需含 xelatex 與 dvisvgm）。',
  diagramExitCode: '工具結束碼 {code}',
  diagramTooLarge: '輸出過大',
  diagramInvalidSvg: '繪圖結果不是有效的 SVG',
  diagramCrashed: '繪圖程式發生錯誤',
  diagramRefRefused: '不允許的引用路徑：{path}',
  diagramTikzRefused: 'TikZ 原始碼含不允許的指令：{token}',
  vegaExternalData: '不支援外部資料',
  vegaNotObject: '規格必須是 JSON 物件',
  wavedromNoSvg: 'WaveDrom 沒有輸出 SVG',
  wavedromNoSignal: 'WaveJSON 需要 signal、assign 或 reg',
  tikzSkipped: '已略過 TikZ 圖',
  tikzQuestion: '這份文件含 TikZ。編譯時會執行 TeX，可能讀取檔案或網路路徑。要執行嗎？',
  tikzNo: '不要',
  tikzOnce: '執行一次',
  tikzAlways: '這份文件一律允許',
  tikzNotRun: 'TikZ 圖未執行',
  diagramLarge: '圖表很大（{size}），繪製時視窗可能暫時沒有回應',
  diagramDrawAnyway: '仍要繪製',
  diagramLargeNotDrawn: '圖表很大（{size}），未繪製',
  diagramName: '{name} 圖',
  diagramEnlarge: '{name} 圖，按一下或按 Enter 放大檢視',
  image: '圖片',
  zoomIn: '放大 (+)',
  zoomOut: '縮小 (−)',
  zoomFit: '符合視窗',
  zoomFitTitle: '符合視窗 (0)',

  // Limits.
  tooDeep: '此文件巢狀層數異常深（{n} 層），開啟可能讓程式長時間沒有回應。',
  tooLarge: '此文件的結構異常龐大，開啟可能讓程式長時間沒有回應或用光記憶體。',
  showPlain: '以純文字顯示',
  imageTooLarge: '圖片太大（{size}），未載入',
  imageTotalTooLarge: '文件的圖片總量太大，這張圖片（{size}）未載入',
  imageTooManyPixels: '圖片太大（{width} × {height} 像素），未載入',
  imageTotalTooManyPixels: '文件的圖片解碼後總量太大，這張圖片（{width} × {height} 像素）未載入',
  imageUnknownSize: '無法確認這張圖片的寬高，未載入',
  imageLoadAnyway: '仍要載入',

  // What the backend reports, by code.
  errNoDocument: '尚未開啟文件',
  errTabClosed: '分頁已關閉',
  errExportOutdated: '畫面上的文件已變更，未匯出 PDF',
  errTikzOutdated: '畫面上的文件已變更，未執行 TikZ',
  errOutdated: '畫面上的文件已變更',
  errTooDeep: '此文件巢狀層數異常深（{depth} 層），開啟可能讓程式長時間沒有回應。',
  errTooLarge: '此文件的結構異常龐大，開啟可能讓程式長時間沒有回應或用光記憶體。',
  errSettingsNotSaved: '無法儲存設定',
  errSettingsNotOpened: '無法開啟設定檔',
  errCannotRead: '無法讀取此檔案',
  errNotUtf8: '無法以 UTF-8 讀取此檔案',
  errCannotShow: '無法顯示此檔案',
  errNotLinked: '文件中沒有這個連結',
  errNotLocal: '不開啟本機磁碟以外的檔案',
  errNotFound: '找不到 {path}',
  errCannotOpen: '無法開啟檔案',
  errCannotReveal: '無法在資料夾中顯示',
  errPdfOnly: '只能匯出為 .pdf 檔',
  errPdfFailed: 'PDF 匯出失敗',
  errPdfTimeout: 'PDF 匯出逾時',
  errUnsupported: '此系統不支援這項功能',
  errUnknown: '發生錯誤',
  detailSeparator: '：',

  // Menu bar.
  menuBar: '選單',
  menuFile: '檔案',
  menuView: '檢視',
  menuHelp: '說明',
  menuOpen: '開啟…',
  menuRecent: '開啟最近的檔案',
  menuNoRecent: '沒有最近的檔案',
  menuClearRecent: '清除清單',
  menuPrint: '列印…',
  menuExport: '匯出 PDF…',
  menuCloseTab: '關閉分頁',
  menuExit: '結束',
  menuToc: '目錄',
  menuTheme: '主題',
  menuLanguage: '語言',
  langSystem: '跟隨系統',
  langZh: '繁體中文',
  langEn: 'English',
  menuShortcuts: '快捷鍵',
  menuProject: '專案網頁',
  menuAbout: '關於 md-viewer',

  // Dialogs.
  close: '關閉',
  shortcutsTitle: '快捷鍵',
  scOpen: '開啟檔案',
  scPrint: '列印',
  scExport: '匯出 PDF',
  scCloseTab: '關閉分頁',
  scNextTab: '下一個分頁',
  scPrevTab: '上一個分頁',
  scBack: '上一頁（目錄中跳過的段落）',
  scForward: '下一頁',
  scReload: '重新讀取文件',
  scMenu: '選單',
  scMenuKeys: '開啟「檔案」／「檢視」／「說明」選單',
  scTabRow: '在分頁列上切換分頁',
  scTocFold: '在目錄中收合／展開',
  scZoomOpen: '放大檢視選取的圖表或圖片',
  scZoom: '放大檢視時：放大／縮小／符合視窗',
  scZoomMove: '放大檢視時：移動',
  aboutTitle: '關於 md-viewer',
  aboutTagline: '離線的 Markdown 檢視器',
  aboutVersion: '版本 {version}',
  aboutLicense: '以 MIT 授權條款釋出',
} as const;

export type MessageId = keyof typeof zhTW;
type Catalog = Record<MessageId, string>;

const en: Catalog = {
  back: 'Back',
  backTitle: 'Back (Alt+←)',
  forward: 'Forward',
  forwardTitle: 'Forward (Alt+→)',
  toc: 'Contents',
  theme: 'Theme: {name}',
  themeSystem: 'System',
  themeLight: 'Light',
  themeDark: 'Dark',
  print: 'Print',
  printTitle: 'Print (Ctrl+P)',
  exportPdf: 'Export PDF',
  exportTitle: 'Export PDF (Ctrl+Shift+E)',

  tabs: 'Tabs',
  closeTab: 'Close {name}',
  tocToggle: 'Subheadings of “{heading}”',

  words: '{n} words',
  refreshedAt: 'Refreshed automatically at {time}',
  revealed: 'Shown in its folder: {name}',
  diagramsDone: 'Diagrams {done}/{total} done',

  emptyHint: 'Drop a .md file here, or press Ctrl+O to open one',
  emptyRecent: 'Recent files',
  onlyMarkdown: 'Only .md or .markdown files can be opened',
  linkMissing: 'Cannot find {path}',
  recentMissing: 'Cannot find {path}; removed it from the recent files',

  waitDiagrams: 'Waiting for {n} diagrams…',
  outputNow: 'Don’t wait, output now',
  cancel: 'Cancel',
  printOutdated: 'The document on screen changed; nothing was printed',
  exported: 'Exported {name}',
  openFile: 'Open',
  revealInFolder: 'Show in folder',

  showSource: 'Show source',
  diagramDrawing: 'Drawing {name} diagram…',
  diagramMissingTool: '{name} diagram cannot be shown: {tool} not found',
  diagramTimeout: '{name} diagram timed out ({secs} s)',
  diagramFailed: '{name} diagram failed',
  openSettings: 'Open settings file',
  hintJava: 'Install Java and download plantuml.jar, then set its path in the settings.',
  hintPlantumlJar:
    'Download plantuml.jar and set its path as tools.plantuml_jar in the settings file, or in the PLANTUML_JAR environment variable.',
  hintD2: 'Install d2 from d2lang.com, or set its path as tools.d2 in the settings file.',
  hintTex: 'Install TeX Live or MiKTeX (with xelatex and dvisvgm).',
  diagramExitCode: 'The tool exited with code {code}',
  diagramTooLarge: 'The output is too large',
  diagramInvalidSvg: 'The drawing is not valid SVG',
  diagramCrashed: 'The drawing code crashed',
  diagramRefRefused: 'Reference not allowed: {path}',
  diagramTikzRefused: 'The TikZ source uses a command that is not allowed: {token}',
  vegaExternalData: 'External data is not supported',
  vegaNotObject: 'The spec must be a JSON object',
  wavedromNoSvg: 'WaveDrom produced no SVG',
  wavedromNoSignal: 'WaveJSON needs signal, assign or reg',
  tikzSkipped: 'TikZ diagram skipped',
  tikzQuestion:
    'This document contains TikZ. Compiling it runs TeX, which may read files or network paths. Run it?',
  tikzNo: 'No',
  tikzOnce: 'Run once',
  tikzAlways: 'Always allow for this document',
  tikzNotRun: 'TikZ diagram not run',
  diagramLarge: 'Large diagram ({size}); the window may stop responding while it is drawn',
  diagramDrawAnyway: 'Draw anyway',
  diagramLargeNotDrawn: 'Large diagram ({size}); not drawn',
  diagramName: '{name} diagram',
  diagramEnlarge: '{name} diagram; click or press Enter to enlarge',
  image: 'Image',
  zoomIn: 'Zoom in (+)',
  zoomOut: 'Zoom out (−)',
  zoomFit: 'Fit',
  zoomFitTitle: 'Fit to window (0)',

  tooDeep:
    'This document nests unusually deeply ({n} levels). Opening it could leave the application unresponsive for a long time.',
  tooLarge:
    'This document’s structure is unusually large. Opening it could leave the application unresponsive or out of memory.',
  showPlain: 'Show as plain text',
  imageTooLarge: 'Image too large ({size}); not loaded',
  imageTotalTooLarge: 'The document’s images are too large in total; this one ({size}) was not loaded',
  imageTooManyPixels: 'Image too large ({width} × {height} pixels); not loaded',
  imageTotalTooManyPixels:
    'The document’s images are too large in total once decoded; this one ({width} × {height} pixels) was not loaded',
  imageUnknownSize: 'Could not tell this image’s width and height; not loaded',
  imageLoadAnyway: 'Load anyway',

  errNoDocument: 'No document is open',
  errTabClosed: 'The tab was closed',
  errExportOutdated: 'The document on screen changed; no PDF was exported',
  errTikzOutdated: 'The document on screen changed; TikZ was not run',
  errOutdated: 'The document on screen changed',
  errTooDeep:
    'This document nests unusually deeply ({depth} levels). Opening it could leave the application unresponsive for a long time.',
  errTooLarge:
    'This document’s structure is unusually large. Opening it could leave the application unresponsive or out of memory.',
  errSettingsNotSaved: 'Cannot save the settings',
  errSettingsNotOpened: 'Cannot open the settings file',
  errCannotRead: 'Cannot read this file',
  errNotUtf8: 'This file is not UTF-8 text',
  errCannotShow: 'Cannot show this file',
  errNotLinked: 'The document has no such link',
  errNotLocal: 'Only files on this computer’s drives are opened',
  errNotFound: 'Cannot find {path}',
  errCannotOpen: 'Cannot open the file',
  errCannotReveal: 'Cannot show it in its folder',
  errPdfOnly: 'Only .pdf files can be exported',
  errPdfFailed: 'PDF export failed',
  errPdfTimeout: 'PDF export timed out',
  errUnsupported: 'Not supported on this system',
  errUnknown: 'Something went wrong',
  detailSeparator: ': ',

  menuBar: 'Menu',
  menuFile: 'File',
  menuView: 'View',
  menuHelp: 'Help',
  menuOpen: 'Open…',
  menuRecent: 'Open Recent',
  menuNoRecent: 'No recent files',
  menuClearRecent: 'Clear List',
  menuPrint: 'Print…',
  menuExport: 'Export PDF…',
  menuCloseTab: 'Close Tab',
  menuExit: 'Exit',
  menuToc: 'Contents',
  menuTheme: 'Theme',
  menuLanguage: 'Language',
  langSystem: 'System',
  langZh: '繁體中文',
  langEn: 'English',
  menuShortcuts: 'Keyboard Shortcuts',
  menuProject: 'Project Website',
  menuAbout: 'About md-viewer',

  close: 'Close',
  shortcutsTitle: 'Keyboard Shortcuts',
  scOpen: 'Open a file',
  scPrint: 'Print',
  scExport: 'Export PDF',
  scCloseTab: 'Close the tab',
  scNextTab: 'Next tab',
  scPrevTab: 'Previous tab',
  scBack: 'Back (to the section visited before)',
  scForward: 'Forward',
  scReload: 'Read the document again',
  scMenu: 'Menu',
  scMenuKeys: 'Open the File / View / Help menu',
  scTabRow: 'Move between tabs in the tab row',
  scTocFold: 'Fold / unfold in the contents',
  scZoomOpen: 'Enlarge the focused diagram or image',
  scZoom: 'While enlarged: zoom in / zoom out / fit',
  scZoomMove: 'While enlarged: move',
  aboutTitle: 'About md-viewer',
  aboutTagline: 'An offline Markdown viewer',
  aboutVersion: 'Version {version}',
  aboutLicense: 'Released under the MIT License',
};

export type Lang = 'zh-TW' | 'en';
export type LanguageSetting = 'system' | Lang;

export const catalogs: Record<Lang, Catalog> = { 'zh-TW': zhTW, en };

let current: Lang = 'zh-TW';
const listeners: (() => void)[] = [];

export function language(): Lang {
  return current;
}

/** Switches the interface language; whoever listens relabels what is on screen. */
export function setLanguage(lang: Lang): void {
  if (lang === current) return;
  current = lang;
  for (const listener of listeners) listener();
}

export function onLanguageChange(listener: () => void): void {
  listeners.push(listener);
}

/** The language a setting means: one chosen, or else the system's (`zh*` is Chinese). */
export function resolveLanguage(setting: unknown, system: string): Lang {
  if (setting === 'zh-TW' || setting === 'en') return setting;
  return system.toLowerCase().startsWith('zh') ? 'zh-TW' : 'en';
}

export function t(id: MessageId, params: Record<string, string | number> = {}): string {
  return catalogs[current][id].replace(/\{(\w+)\}/g, (whole, name: string) =>
    name in params ? String(params[name]) : whole,
  );
}

/** A size in bytes, for people: `512 KB`, `75.4 MB`, `1.2 GB`. */
export function sizeText(bytes: number, unit?: 'KB'): string {
  const KB = 1024;
  const MB = KB * 1024;
  const GB = MB * 1024;
  const fixed = (n: number) => n.toLocaleString(undefined, { maximumFractionDigits: 1, minimumFractionDigits: 1 });
  if (unit === 'KB' || bytes < MB) return `${Math.ceil(bytes / KB).toLocaleString()} KB`;
  if (bytes < GB) return `${fixed(bytes / MB)} MB`;
  return `${fixed(bytes / GB)} GB`;
}

/** Appends what the system said, if anything. */
const withDetail = (text: string, detail: unknown) =>
  typeof detail === 'string' && detail.trim() ? `${text}${t('detailSeparator')}${detail}` : text;

const ERROR_IDS: Record<string, MessageId> = {
  noDocument: 'errNoDocument',
  tabClosed: 'errTabClosed',
  exportOutdated: 'errExportOutdated',
  tikzOutdated: 'errTikzOutdated',
  outdated: 'errOutdated',
  tooDeep: 'errTooDeep',
  tooLarge: 'errTooLarge',
  settingsNotSaved: 'errSettingsNotSaved',
  settingsNotOpened: 'errSettingsNotOpened',
  cannotRead: 'errCannotRead',
  notUtf8: 'errNotUtf8',
  cannotShow: 'errCannotShow',
  notLinked: 'errNotLinked',
  notLocal: 'errNotLocal',
  notFound: 'errNotFound',
  cannotOpen: 'errCannotOpen',
  cannotReveal: 'errCannotReveal',
  pdfOnly: 'errPdfOnly',
  pdfFailed: 'errPdfFailed',
  pdfTimeout: 'errPdfTimeout',
  unsupported: 'errUnsupported',
};

/** A failure in words: a backend `{ code, ...params, detail? }`, an `Error`, or text. */
export function errorText(error: unknown): string {
  if (typeof error === 'object' && error !== null && 'code' in error) {
    const { code, detail, ...params } = error as { code: unknown; detail?: unknown } & Record<string, string>;
    // Only the table's own codes: `toString` is not one.
    const known = typeof code === 'string' && Object.prototype.hasOwnProperty.call(ERROR_IDS, code);
    const id = known ? ERROR_IDS[code as string] : undefined;
    return withDetail(id ? t(id, params) : t('errUnknown'), detail);
  }
  if (error instanceof Error) return error.message;
  return String(error);
}

const HINTS: Record<string, MessageId> = {
  Java: 'hintJava',
  'plantuml.jar': 'hintPlantumlJar',
  d2: 'hintD2',
  TeX: 'hintTex',
};

/** Title and body of the box shown for a diagram that could not be drawn. */
export function diagramErrorText(
  name: string,
  error: Exclude<DiagramError, { type: 'consentRequired' }>,
): [title: string, body: string] {
  switch (error.type) {
    case 'missingTool': {
      const hint = HINTS[error.tool];
      return [t('diagramMissingTool', { name, tool: error.tool }), hint ? t(hint) : ''];
    }
    case 'timeout':
      return [t('diagramTimeout', { name, secs: error.secs }), ''];
    case 'failed':
      return [t('diagramFailed', { name }), error.detail];
    case 'exitCode':
      return [t('diagramFailed', { name }), t('diagramExitCode', { code: error.code })];
    case 'tooLarge':
      return [t('diagramFailed', { name }), t('diagramTooLarge')];
    case 'invalidSvg':
      return [t('diagramFailed', { name }), t('diagramInvalidSvg')];
    case 'crashed':
      return [t('diagramFailed', { name }), t('diagramCrashed')];
    case 'refRefused':
      return [t('diagramFailed', { name }), t('diagramRefRefused', { path: error.path })];
    case 'tikzRefused':
      return [t('diagramFailed', { name }), t('diagramTikzRefused', { token: error.token })];
  }
}
