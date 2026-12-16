# Menu bar and interface languages Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An app-drawn menu bar (檔案／檢視／說明) and Traditional Chinese / English interface text, with the backend sending codes instead of Chinese sentences.

**Architecture:** The backend's errors become one serde enum tagged `code` (`AppError`), and diagram errors get a variant per message, so no backend string is interface text. The frontend gets one typed catalog (`src/i18n.ts`) that every interface string goes through; a language switch re-labels the shell, tabs, contents, status bar and diagram boxes in place. The menu is a self-contained widget (`src/ui/menu.ts`) driven by a plain model; `viewer.ts` builds the model and routes every action through `Viewer.open/select/close/reload`, so the printing guard covers the menu too.

**Tech Stack:** Tauri 2 (Rust, serde), Vite + vanilla TypeScript, Vitest + jsdom, cargo test.

**Spec:** `docs/superpowers/specs/2026-12-15-tabs-menu-design.md` (sections "Menu bar" and "Languages").

## Global Constraints

- Offline; CSP unchanged; no new runtime dependency; no network access.
- Menu: 檔案 (開啟 Ctrl+O, 開啟最近的檔案 ▸ up to 10 newest first then 清除清單, 列印 Ctrl+P, 匯出 PDF Ctrl+Shift+E, 關閉分頁 Ctrl+W, 結束), 檢視 (目錄, 主題 ▸ 跟隨系統／淺色／深色, 語言 ▸ 跟隨系統／繁體中文／English), 說明 (快捷鍵, 專案網頁 → `https://github.com/kamira/md-viewer`, 關於 md-viewer).
- Access keys: 檔案 F, 檢視 V, 說明 H. Roles `menubar`, `menu`, `menuitem`, `menuitemradio`; `aria-expanded`, `aria-checked`, `aria-disabled`.
- Settings: `language: "system" | "zh-TW" | "en"`, default `"system"`; unknown values → `"system"`. System: `zh*` → zh-TW, else en.
- The document's own text is never translated.
- Commits authored and committed by `kamira <superfishman9@gmail.com>` on `v0.2-tabs-menu`.

## Review Focus

1. Language switch while tabs are open, diagrams are in error/consent state and the status bar shows a refresh time: everything already on screen must change language, not only what is drawn next. → Task 4 test `switching language relabels what is on screen`.
2. A menu action while a print/export runs (open, recent file, close tab, switch, reload): held exactly like the keyboard. → Task 6 test `menu actions are held while printing`.
3. A recent file deleted since it was listed: toast, removed from the list, no tab flashes. → Task 6 test `a missing recent file is removed with a notice`.
4. A settings file with `"language": "fr"` or a number: loads with `system`, keeps the other settings. → Task 2 Rust test `unknown_language_falls_back_to_system`.
5. Alt pressed and released with the menu open, or Alt used in Alt+← (history): Alt alone toggles menu focus only when no other key came between press and release. → Task 5 test `Alt+arrow does not focus the menu`.

---

### Task 1: Backend errors as codes

**Files:**
- Create: `src-tauri/src/error.rs`
- Modify: `lib.rs`, `commands.rs`, `files.rs`, `document.rs`, `pdf.rs`, `diagrams/{mod,runner,refs,tikz,pikchr,d2,plantuml}.rs`

**Interfaces:**
- Produces `AppError` (`#[serde(tag = "code", rename_all = "camelCase")]`), variants: `NoDocument`, `TabClosed`, `ExportOutdated`, `TikzOutdated`, `SettingsNotSaved { detail }`, `SettingsNotOpened { detail }`, `CannotRead { detail }`, `NotUtf8`, `CannotShow { detail }`, `NotLinked`, `NotLocal`, `NotFound { path }`, `CannotOpen { detail }`, `CannotReveal { detail }`, `PdfOnly`, `PdfFailed`, `PdfTimeout`, `Unsupported`. Every command returns `Result<_, AppError>`.
- `DiagramError` (still tagged `type`): `MissingTool { tool }` (hint dropped; tool is one of `Java`, `plantuml.jar`, `d2`, `TeX`), `Failed { detail }` (raw tool/OS text), `ExitCode { code: i32 }`, `TooLarge`, `InvalidSvg`, `Crashed`, `RefRefused { path }`, `TikzRefused { token }`, `Timeout { secs }`, `ConsentRequired`.
- `DiagramError::tool_failed(detail: String, code: Option<i32>) -> DiagramError`: blank detail → `ExitCode { code: code.unwrap_or(-1) }`. `ToolOutput` gains `code: Option<i32>`; the runner no longer writes text into `stderr`.

- [ ] Step 1: tests: `errors_serialize_as_codes_with_params` (e.g. `NotFound{path:"a"}` → `{"code":"notFound","path":"a"}`, `PdfOnly` → `{"code":"pdfOnly"}`), `diagram_errors_carry_no_sentences` (`MissingTool` JSON has no `hint`; `RefRefused` carries `path`), `a_silent_failing_tool_reports_its_exit_code`; update existing assertions on Chinese strings to the variants.
- [ ] Step 2: `cargo test` fails to compile/fails.
- [ ] Step 3: implement; `grep -rn '[一-龥]' src-tauri/src` shows only comments and test data.
- [ ] Step 4: `cargo test`, `cargo clippy --all-targets -- -D warnings` pass.

### Task 2: Language setting, recent files, PDF dialog

**Files:** `settings.rs`, `commands.rs`, `lib.rs`, `capabilities/default.json`

**Interfaces:**
- `settings::Language { System, ZhTw ("zh-TW"), En ("en") }`, deserialized leniently: any unknown value or type → `System` (custom `Deserialize` via `serde_json::Value`).
- `update_ui_settings` gains `language: Option<Language>`.
- `check_recent(path: String) -> bool`: false if the file is gone, and then it is removed from `recent_files`. `clear_recent()`.
- `export_pdf(tab, language: Language)`: dialog title 匯出 PDF / Export PDF, filter name PDF 文件 / PDF document (`System` → zh-TW; the frontend always sends a resolved language).
- Capability: add `core:window:allow-close` (結束).

- [ ] Tests: `unknown_language_falls_back_to_system` (`"fr"`, `3`, missing → System; other fields kept), `language_round_trips` (`"zh-TW"`, `"en"`), `a_missing_recent_file_is_removed`, `clearing_empties_the_recent_files`, `pdf_dialog_text_follows_the_language`.
- [ ] Implement; cargo test + clippy pass. Commit Tasks 1–2 together ("backend: errors as codes, language setting").

### Task 3: Translation catalog

**Files:** Create `src/i18n.ts`, `src/__tests__/i18n.test.ts`.

**Interfaces:**
- `type Lang = 'zh-TW' | 'en'`; `type LanguageSetting = 'system' | Lang`.
- `const zhTW = {...} as const` keyed by message id, values `string` with `{name}` placeholders; `const en: Record<MessageId, string>` where `MessageId = keyof typeof zhTW` — a missing id in `en` fails `tsc`, and `t()` only takes a `MessageId`.
- `t(id: MessageId, params?: Record<string, string | number>): string`, `language(): Lang`, `setLanguage(lang: Lang)`, `resolveLanguage(setting: unknown, system: string): Lang`, `onLanguageChange(fn): void`.
- `errorText(error: unknown): string` (AppError code → message, `detail` appended after `：`/`: `; a plain string passes through), `diagramErrorTitle/Body` helpers in diagrams.ts use `t`.

- [ ] Tests: `every language has every message with the same placeholders`, `resolveLanguage` (`system`+`zh-HK` → zh-TW, `system`+`en-US` → en, `fr` → system rule), `t` fills placeholders, `errorText` for code, code+detail, string.

### Task 4: Every interface string through the catalog

**Files:** `ui/shell.ts`, `tab.ts`, `ui/toc.ts`, `diagrams.ts`, `print.ts`, `viewer.ts`, `renderers/vega.ts`, `renderers/wavedrom.ts`, `index.html`.

- Shell static text set by `labelShell(shell)` (called at creation and on language change). Tab status kept as data (`refresh?: {kind:'refreshed', time} | {kind:'revealed', name}`, words count, diagrams done/total) and rendered with `t` in `Viewer.showCurrent`. `Tab.relabel()` repaints its button and contents toggles (`relabelToc(container)`). `relabelDiagrams(root)` redraws pending labels, error, skipped and consent boxes from what is kept per box (WeakMap). `document.documentElement.lang` follows (`zh-Hant` / `en`). Toasts use `errorText`.
- [ ] Test `switching language relabels what is on screen` (toolbar, tab ✕ label, status words/refresh, toc toggle label, a missingTool box, a consent box).

### Task 5: Menu bar widget

**Files:** Create `src/ui/menu.ts`, `src/__tests__/menu.test.ts`; styles in `app.css` (+ `print.css` hides `.menubar`).

**Interfaces:**
- `MenuItem = { kind:'action', id, label, shortcut?, disabled?, run } | { kind:'radio', id, label, checked, run } | { kind:'submenu', id, label, items: () => MenuItem[] } | { kind:'separator' }`; `MenuSpec = { id, label, key: string /* access key */, items: () => MenuItem[] }`.
- `class MenuBar { constructor(root: HTMLElement, menus: () => MenuSpec[]); readonly element; handleKey(e: KeyboardEvent): boolean /* document-level Alt handling */; close(); relabel() }`. Items are rebuilt from the model each time a menu opens (that is when recent files are read).
- Keyboard: Alt press+release alone toggles focus on the first menu title; Alt+F/V/H opens that menu; ←/→ move between menu titles (and open the neighbour when one is open; → on a submenu item opens it, ← in a submenu closes it); ↑/↓ move within, wrapping, skipping disabled and separators; Home/End; Enter/Space choose (on a title: open); Esc closes one level, then returns focus to where it was; click outside closes; hover over another title while one is open switches.
- [ ] Tests (each named after the behaviour): opens with a click and closes outside, Alt focuses the first menu, Alt+F opens 檔案, `Alt+arrow does not focus the menu`, arrows wrap and skip disabled items, ←/→ move between open menus, submenu in/out, Enter/Space choose and close, Esc closes and gives focus back, hover switches only while open, ARIA roles/expanded/checked/disabled.

### Task 6: Menu wired into the window; dialogs; toolbar

**Files:** `viewer.ts`, `main.ts`, `ui/shell.ts` (menubar slot; 開啟 removed from toolbar), create `ui/dialogs.ts`, tests in `viewer.test.ts`.

**Interfaces:**
- `Host` gains `exit(): void`, `appVersion(): Promise<string>`, `systemLanguage(): string`.
- `Viewer.menus(): MenuSpec[]` builds the model; actions: `pickAndOpen`, `openRecent(path)` (→ `check_recent`, missing → toast `recentMissing` + nothing opened; else `open`), `clear_recent`, print/export (through the shell buttons, as the keys do), `close()`, `host.exit()`, `toggleToc`, `setTheme(t)`, `setLanguage(l)`, `showShortcuts`, `openUrl(PROJECT_URL)`, `showAbout`. Disabled: 列印/匯出 PDF without a document, 關閉分頁 without a tab. The empty screen's recent list uses `openRecent` too.
- `dialogs.ts`: `showDialog(shell, title, body: Node[])` → modal `<dialog>` with a close button; shortcuts list and about (name, version, `MIT` from LICENSE, project URL as a button that opens it).
- `Settings` gains `language`; `setLanguage` saves `{ language }` and applies at once.
- [ ] Tests: `menu actions are held while printing`, `a missing recent file is removed with a notice`, `clearing the recent files`, `the language menu switches and saves`, `the theme menu checks the current theme`, `print, export and close tab are disabled without a document`, `the toolbar has no open button`, `about shows the version`.

### Task 7: Leftovers

- Startup race: `Viewer.start()` calls `reset_tabs` first (before `get_settings`), and `main.ts` registers the drag-drop and `open-requested` listeners only after `reset_tabs` resolved: split `start()` into `prepare()` (reset_tabs) and `start()`.
- Tab row: `.tab-handle[role=tab]` gets `id="tab-<n>"`, `aria-controls="page-<n>"`; the scroller gets `role="tabpanel"`, `id="page-<n>"`, `aria-labelledby`. ←/→ (and Home/End) on a focused tab handle select and focus the neighbour (through `Viewer.select`).
- `src-tauri/icons/icon.svg` line 2 comment: only horizontal and vertical edges fall on the 16 px grid.
- [ ] Tests: `opens nothing dropped before the tabs were reset`? (order check: `reset_tabs` is the first call), `tabs and pages are linked for assistive technology`, `←/→ move between tabs`.

### Task 8: Verify and ship

- [ ] `npx tsc --noEmit`, `npm test`, `cargo test`, `cargo clippy --all-targets -- -D warnings`.
- [ ] Dev app by eye (light and dark): each menu by mouse and Alt+F, language both ways, theme from the menu, a recent file, About and 快捷鍵.
- [ ] Commit as kamira, push `v0.2-tabs-menu`; hand-over note in the shared notes folder.
