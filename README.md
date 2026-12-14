# md-viewer

輕量、完全離線的 Markdown 檢視器，用 Rust（Tauri 2）打造。雙擊 `.md` 就能開啟，支援各種圖表語法與 LaTeX 數學式，可以直接列印或匯出 PDF。

> 🚧 **開發中**：目前正在依照[實作計畫](docs/superpowers/plans/2026-12-14-md-viewer.md)逐項實作，尚未發佈可安裝的版本。

## 功能

- **一般 Markdown**：GFM（表格、任務清單、刪除線、自動連結、註腳）、程式碼語法上色、相對路徑圖片
- **數學式**：KaTeX，支援 `$…$`、`$$…$$` 與 ` ```math ` 區塊
- **圖表**（用 fenced code block 的語言標籤辨識）：

  | 語言標籤 | 繪製方式 | 需要另外安裝 |
  |---|---|---|
  | `mermaid` | mermaid.js | — |
  | `vega`、`vega-lite` | vega-embed | — |
  | `wavedrom` | WaveDrom | — |
  | `dot`、`graphviz` | viz.js（WebAssembly） | — |
  | `pikchr` | Pikchr（內建於程式） | — |
  | `plantuml`、`puml` | PlantUML | Java + `plantuml.jar` |
  | `d2` | D2 | `d2` |
  | `tikz` | xelatex（或 latex）+ dvisvgm | TeX Live 或 MiKTeX |

- **閱讀體驗**：左側目錄（捲動時高亮目前章節）、淺色和深色主題、存檔後自動重新整理並保留捲動位置、文件間的連結可以上一頁／下一頁
- **列印與 PDF**：Ctrl+P 列印；Ctrl+Shift+E 直接匯出 PDF（Windows 使用 WebView2，圖表不會跨頁切開）

## 安全與隱私

- 執行時**完全不連網**：所有 JS 函式庫都打包在程式裡，PlantUML、D2、TikZ 也只呼叫你電腦上的工具。
- 文件中的 `<script>`、事件屬性與 `javascript:` 連結都會被移除。
- PlantUML 以 ALLOWLIST 安全模式執行（禁止從網址 include）；LaTeX 一律關閉 shell-escape。

## 外部工具（選用）

只有用到對應的圖表時才需要安裝。缺少工具時，該張圖的位置會顯示安裝提示，其餘內容照常顯示。

- **PlantUML**：安裝 Java，下載 `plantuml.jar`，在設定檔指定 `tools.plantuml_jar` 或設定環境變數 `PLANTUML_JAR`
- **D2**：從 [d2lang.com](https://d2lang.com) 安裝，放在 `PATH` 或在設定檔指定 `tools.d2`
- **TikZ**：安裝 TeX Live 或 MiKTeX（需含 `xelatex` 與 `dvisvgm`）；使用 xelatex 時支援中文標籤

## 平台

第一版以 Windows 10/11 為主（需要 WebView2，Windows 11 已內建）。macOS 與 Linux 可以建置，但「匯出 PDF」會改用系統列印對話框。

## 開發

```
npm ci
npm test
cargo test --manifest-path src-tauri/Cargo.toml
npm run tauri dev
```

設計文件：[docs/superpowers/specs/2026-12-14-md-viewer-design.md](docs/superpowers/specs/2026-12-14-md-viewer-design.md)

## 授權

MIT
