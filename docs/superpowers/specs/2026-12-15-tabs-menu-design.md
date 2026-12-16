# md-viewer v0.2.0: tabs, section history, collapsible contents, menu bar, languages, icon

Date: 2026-12-15. Builds on `2026-12-14-md-viewer-design.md` (v0.1.0); everything that
design fixes (offline, CSP, sanitizing, link safety, TikZ consent, printing) still holds.

## Intent

After using v0.1.0 the owner wants md-viewer to behave like an ordinary desktop
document reader: several documents open side by side in one window, a table of
contents that is easy to move around in, and a familiar menu. The app also has to
stop wearing Tauri's logo.

Success: a reader opens three `.md` files from Explorer and finds them as three tabs
in one window; follows a link to a fourth file and gets a fourth tab (or the existing
one); jumps around the contents and steps back and forward through those jumps; folds
long sections away; finds Open, Open Recent, Help and the language in a menu that
matches the theme; and sees md-viewer's own icon on the taskbar.

## Goals

1. **Tabs** in one window, one tab per document.
2. **上一頁／下一頁** move through the sections visited in the current tab, not between documents.
3. **Collapsible table of contents.**
4. **Menu bar** drawn by the app, with Open, Open Recent, Help and language switching.
5. **Interface languages:** Traditional Chinese and English.
6. **An original app icon**, replacing the Tauri template icon.
7. Release as **v0.2.0**.

## Non-goals

- Reordering tabs by dragging, or dragging a tab out into its own window.
- Restoring the open tabs after the app restarts.
- Saving which contents sections were folded.
- More languages than the two above. The catalog format must make a third easy to add, but none is added.
- Editing documents.

## Anti-goals (a failure even if it works)

- Any loosening of v0.1.0's safety rules: a tab is a document like any other, and every
  rule that held per window now holds per tab. A link in one tab must never reach a
  file that only another tab's document links to; a TikZ consent given in one tab never
  covers another.
- A light strip at the top of the window in dark theme.
- Interface text left hard-coded in one language.
- Any network access, including for the icon or translations.

## Decided with the owner

- **Tabs** sit under the toolbar. Window layout, top to bottom: menu bar, toolbar, tab
  row, then contents pane + document, then status bar.
  ```
  ┌ md-viewer ─────────────────────────── _ □ ✕ ┐
  │ 檔案  檢視  說明                              │  menu bar (app-drawn)
  │ ← →  目錄 ◐              列印  匯出 PDF      │  toolbar
  │ [showcase.md ✕] [second.md ✕]               │  tab row
  │ 目錄 │ document                              │
  │ status bar                                   │
  ```
- **Every way of opening a file opens or switches to a tab:** Explorer / a second launch,
  drag and drop, 開啟, 開啟最近的檔案, and a link in a document to another `.md` file. A file that is
  already open switches to its tab instead of opening a second one (paths compared after
  making them absolute, case-insensitively on Windows). A link with a fragment
  (`second.md#段落`) then scrolls to that section.
- **上一頁／下一頁 and Alt+←/→** step through the sections visited in the current tab: a jump
  from the contents pane or a `#fragment` link in the same document adds an entry. Each
  tab has its own history. Links to other documents no longer go into any history.
- **Contents folding:** each heading that has deeper headings under it gets a ▸/▾ toggle.
  Every document opens fully expanded; the folded state is not kept.
- **Menu bar drawn by the app (option B)**, so it follows light/dark theme. Chosen over the
  native Windows menu for consistency with dark theme and one translation catalog.
  - 檔案: 開啟 (Ctrl+O), 開啟最近的檔案 ▸ (up to 10, newest first, then 清除清單), 列印 (Ctrl+P),
    匯出 PDF (Ctrl+Shift+E), 關閉分頁 (Ctrl+W), 結束.
  - 檢視: 目錄 (toggle), 主題 ▸ (跟隨系統／淺色／深色, current one checked), 語言 ▸ (跟隨系統／繁體中文／English, current one checked).
  - 說明: 快捷鍵 (a dialog listing every shortcut), 專案網頁 (opens
    `https://github.com/kamira/md-viewer` in the default browser), 關於 md-viewer (a dialog with name,
    version, license and the project URL).
- **Toolbar** keeps ←, →, 目錄, the theme button, 列印 and 匯出 PDF; 開啟 moves to the menu.
- **Languages:** 繁體中文 and English. Default 跟隨系統: Chinese when the system language
  starts with `zh`, English otherwise. Switching applies at once, without a restart, and is
  remembered.
- **Icon:** an original design, a page outline with "M↓". Shipped with this release.

## Approaches considered

### Menu bar
- **A. Native Windows menu (Tauri menu API).** Standard look and keyboard behaviour for
  free, but Windows draws it light in dark theme, translations live in Rust too, and it
  is hard to test. Rejected by the owner.
- **B. App-drawn HTML menu.** Follows the theme, one translation catalog, testable; the
  keyboard and accessibility behaviour must be written. **Chosen.**

### Tabs (builder's call, recorded here)
- **One webview per tab** (Tauri multi-webview). Keeps the backend's per-window state
  as it is, but needs Tauri's `unstable` feature, and the app-drawn menu's dropdowns
  could not overlap the document, since each webview is a separate native surface.
  Rejected: it rules out option B.
- **One webview, tabs inside the page; the backend keys its state by tab.** Every
  per-window structure in the backend (open document, linked targets, image lookup,
  file watching, TikZ consent, PDF export) becomes per `(window, tab)`. **Chosen.**
- Within that choice, a background tab keeps its rendered page in the DOM, hidden,
  so switching tabs is instant and keeps scroll position and drawn diagrams. A tab that
  is not on screen still gets file-change reloads, done when it is shown again.

## The design

### Tabs
- A tab shows the file name (full path as a tooltip), a ✕ and, while loading, a spinner.
  Middle-click or ✕ closes it. Ctrl+Tab / Ctrl+Shift+Tab cycle, Ctrl+W closes the current one.
- Closing the last tab shows the existing empty screen (recent files + open button); the
  window stays open. 結束 and the window's ✕ close the window with every tab.
- The window title is `<current tab's title> — md-viewer`.
- When too many tabs fit, the row scrolls horizontally; the current tab is kept in view.
- One window. A second launch hands its file to the running app, which opens it as a tab
  and brings the window to the front (it no longer creates a window).
- The backend identifies a tab by an id the frontend assigns, passed with every command
  and carried in every event and every `mdimg` image URL. Closing a tab tells the backend,
  which drops that tab's state and stops watching its file.
- 列印 and 匯出 PDF act on the current tab only.

### Section history
- Each tab keeps a list of positions (heading id or fragment, plus scroll offset) with a
  current index, as the document-level history does today. Opening a document starts
  the tab's history at the top of the page.
- ← / → are disabled at the ends of the current tab's history, and update on tab switch.
- A document reload (file changed) keeps the history; entries whose heading no longer
  exists fall back to their scroll offset.

### Contents folding
- Folding is per heading; a folded heading hides every deeper heading below it up to the
  next heading of the same or higher level.
- Keyboard: on a focused contents item, ← folds and → unfolds.
- The highlight of the current section moves to the nearest visible ancestor when the
  current heading is folded away.
- Fix in passing: the highlight lags one section behind after a jump (found in v0.1.0 acceptance).

### Menu bar
- Opens with a click, with Alt (focus the first menu), or with Alt+the underlined letter
  (檔案 F, 檢視 V, 說明 H). Arrow keys move within and between menus, Enter/Space choose,
  Esc closes, a click outside closes. Hovering moves between menus once one is open.
- ARIA roles `menubar`, `menu`, `menuitem`, `menuitemradio` (theme and language),
  with `aria-expanded`, `aria-checked` and `aria-disabled` as they apply. Disabled items (列印, 匯出 PDF and
  關閉分頁 with no tab) are shown greyed out and skipped by the keyboard.
- Hidden when printing, like the toolbar.
- 開啟最近的檔案 is read from the settings when the menu opens. A recent file that no longer
  exists shows a toast and is removed from the list. 清除清單 empties it.

### Languages
- One catalog per language in the frontend (`zh-TW`, `en`), keyed by message id, with
  `{name}` placeholders. Every interface string goes through it: toolbar, menu, tabs,
  contents title, status bar, toasts, empty screen, dialogs, diagram notices and the
  TikZ consent box.
- The backend stops returning Chinese sentences. Errors and notices it sends become
  `{ code, ...params }` (for example `{ code: "toolMissing", tool: "d2" }`); OS error
  details stay as a raw `detail` string shown after the translated text. The install hints
  for missing tools become catalog entries.
- Things the backend shows itself also follow the language: the PDF save dialog's title
  and file-type name. The frontend passes the current language with those commands.
- Settings gain `language: "system" | "zh-TW" | "en"` (default `"system"`), saved with
  the existing settings file. Unknown values fall back to `"system"`.
- The document's own text is never translated.

### Icon
- An original SVG: a page outline with "M↓". All sizes in `src-tauri/icons/` generated
  from it with `tauri icon`, and the SVG kept as `src-tauri/icons/icon.svg`. The README
  shows it.

### Release
- Version 0.2.0 in `package.json`, `src-tauri/Cargo.toml` and `tauri.conf.json`; README
  updated for tabs, menu, languages and shortcuts; tag `v0.2.0` once merged.

## Constraints

- Everything from the v0.1.0 design's constraints carries over: offline, CSP unchanged,
  no new network access, no new runtime dependency that loads remote content.
- Commits by `kamira <superfishman9@gmail.com>`.
- Windows 10/11 x64, per-user install, unsigned (unchanged).
- Tests: front-end in Vitest (`npm test`), backend in `cargo test`; each new behaviour gets tests.

## Left to the builder

- Module layout of the tab manager, menu and i18n code.
- Exact visual styling of the menu, tab row and fold toggles, within the existing look.
- How the catalog is typed so a missing message id fails the type check.
- Wording of the English strings.
