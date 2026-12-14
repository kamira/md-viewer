# md-viewer 設計文件

日期：2026-12-14
狀態：草稿，待確認

## 1. 目的

做一個獨立、輕量、雙擊 `.md` 就能開的 Markdown 檢視器，用 Rust 寫。能力對標 VS Code 的 Markdown Preview Enhanced（MPE），但不需要開編輯器。主要用途是日常閱讀技術文件，並且能列印或轉成 PDF。

## 2. 目標

- 透過檔案關聯（`.md`、`.markdown`）、命令列參數、拖放或「開啟檔案」來開檔。
- 唯讀預覽：GFM（表格、任務清單、刪除線、自動連結、註腳）、程式碼語法上色、相對路徑圖片。
- LaTeX 數學式：行內 `$...$`、區塊 `$$...$$`、` ```math ` 區塊。
- 圖表（以 fenced code block 的語言標籤辨識）：

  | 語言標籤 | 繪製方式 | 需要外部工具 |
  |---|---|---|
  | `mermaid` | mermaid.js（前端） | 否 |
  | `vega`、`vega-lite` | vega-embed（前端） | 否 |
  | `wavedrom` | wavedrom.js（前端） | 否 |
  | `dot`、`graphviz` | viz.js / WASM（前端） | 否 |
  | `pikchr` | pikchr C 函式庫，編進 Rust 程式 | 否 |
  | `plantuml`、`puml` | `java -jar plantuml.jar -tsvg -pipe` | Java + plantuml.jar |
  | `d2` | `d2 - -`（stdin 輸入，stdout 輸出 SVG） | d2 |
  | `tikz` | 包成 standalone 文件 → `latex` → `dvisvgm` | TeX 發行版（含 dvisvgm） |

- 檔案存檔後自動重新整理預覽，並保留捲動位置。
- 左側目錄（由標題產生），可以收合。
- 淺色和深色主題，預設跟隨系統。
- 列印（Ctrl+P，系統列印對話框）。
- 匯出 PDF（Ctrl+Shift+E）：Windows 用 WebView2 的 `PrintToPdf` 直接存檔，不經過列印對話框。

## 3. 非目標

- 編輯功能（這是檢視器，不是編輯器）。
- 簡報模式、同步捲動、多分頁。開第二個檔案時開新視窗。
- 線上繪圖服務（Kroki、PlantUML server 等）。
- 第一版只保證 Windows。macOS 和 Linux 能建置，但「匯出 PDF」在這兩個平台退回列印對話框（使用者自己選「另存 PDF」）。

## 4. 反目標（就算功能能動，出現這些也算失敗）

- 文件內容送到任何網路服務。程式執行時完全不連網，所有 JS 函式庫都打包在程式裡。
- Markdown 裡的 `<script>` 或事件屬性被執行。
- 啟動到畫面出現超過 1 秒（不含外部工具繪圖的時間）。
- 少了某個外部工具就整頁壞掉。缺工具時只影響那一張圖。

## 5. 限制

- 開發環境：Windows 11，Rust 1.100，Node 26。目前機器上沒有 Java、d2 和 TeX，所以這三種圖的測試要能在缺工具時通過（驗證提示訊息），有工具時才跑實際繪圖的測試。
- PlantUML 部分圖型需要 Graphviz `dot`。PlantUML 內建的 Smetana 引擎可以替代，預設加上 `-Playout=smetana`；使用者可以在設定裡改掉。

## 6. 做法比較

| 方案 | 說明 | 取捨 |
|---|---|---|
| **Tauri 2（採用）** | Rust 後端 + 系統 WebView（Windows 用 WebView2），圖表用官方 JS 函式庫 | 打包、檔案關聯、選單、安裝檔都有現成功能；列印和 PDF 可以直接用 WebView2。要多寫一點 HTML/TS。 |
| wry 自己組裝 | 只用 Tauri 底層的網頁元件 | 程式較小，但選單、檔案關聯、安裝檔都要自己寫，能力和 Tauri 差不多。 |
| 純原生介面（egui 等） | 不用網頁引擎 | Mermaid、Vega、WaveDrom 只有 JS 版本，無法達成需求。 |

使用者選了 Tauri。PlantUML、D2、TikZ 由使用者決定**全部離線**（使用者電腦要自備工具，不用 Kroki）。

## 7. 架構

```
md-viewer/
├─ src-tauri/            Rust 後端
│  ├─ src/main.rs        進入點、視窗、選單、命令列參數、單一實例
│  ├─ src/render.rs      Markdown → HTML（comrak + syntect）
│  ├─ src/diagrams/      外部繪圖：pikchr.rs、plantuml.rs、d2.rs、tikz.rs、mod.rs（共用介面、快取、逾時）
│  ├─ src/sanitize.rs    HTML 消毒（ammonia）
│  ├─ src/watch.rs       檔案監看（notify）
│  ├─ src/pdf.rs         WebView2 PrintToPdf（cfg(windows)）
│  └─ src/settings.rs    設定讀寫（工具路徑、主題）
├─ src/                  前端（Vite + TypeScript，不用 UI 框架）
│  ├─ main.ts            接收 HTML、繪製前端圖表、目錄、主題、捲動保留
│  ├─ renderers/         mermaid.ts、vega.ts、wavedrom.ts、graphviz.ts、math.ts
│  └─ styles/            畫面樣式 + print.css
└─ .github/workflows/    CI：Windows 上跑 cargo test、前端測試、tauri build
```

### 繪製流程

1. Rust 讀檔，用 comrak 解析（啟用 GFM、註腳、數學、front matter 略過）。
2. fenced code block 依語言標籤處理：
   - 前端類（mermaid、vega、vega-lite、wavedrom、dot/graphviz）：輸出 `<div class="diagram" data-lang="..."><pre>原始碼</pre></div>`（原始碼經 HTML 跳脫）。
   - 後端類（pikchr、plantuml、d2、tikz）：先輸出同樣的佔位元素和一個 id，然後在背景執行緒繪製，完成後用事件 `diagram-ready {id, svg | error}` 送到前端替換。
   - 其他語言：syntect 語法上色。
3. 前端收到整頁 HTML 先顯示，接著繪製前端類圖表，再陸續接收後端類圖表。
4. 數學式由 KaTeX 在前端處理（comrak 的 math 擴充先標出範圍）。

### 外部工具

- 尋找順序：設定檔指定的路徑 → 環境變數（`PLANTUML_JAR`、`JAVA_HOME`）→ `PATH`。
- 每次繪圖有逾時（預設 15 秒），逾時就終止子程序並顯示錯誤。
- 以「工具 + 原始碼」的雜湊快取 SVG（記憶體 + 使用者快取資料夾），重新整理時不用重畫沒改過的圖。
- 工具不存在：那張圖的位置顯示提示框，說明缺什麼、去哪裡下載、在設定裡怎麼指定路徑，並附上原始碼。
- 工具執行失敗：顯示工具的錯誤輸出（stderr 截斷到合理長度）。
- 後端產生的 SVG 一樣經過消毒（移除 script、事件屬性、外部參照）。

### 安全

- 允許 Markdown 裡的原始 HTML（常見的 `<details>`、`<br>`、`<img>` 等），但用 ammonia 消毒，移除 script、事件屬性和 `javascript:` 連結。
- CSP：`default-src 'self'`，不允許行內 script，不允許任何外部網路來源；圖片只允許 `self`、`data:` 和 Tauri asset 協定。
- 本機圖片透過 Tauri asset 協定讀取，範圍限制在開啟中的文件所在資料夾（含子資料夾）。
- 文件裡的外部連結（http/https）點擊後用系統預設瀏覽器開，不在檢視器裡開。

### 列印與 PDF

- `print.css`：隱藏目錄和工具列；固定用淺色主題；圖表、表格、程式碼區塊設 `break-inside: avoid`；標題設 `break-after: avoid`。
- 列印前等所有圖表繪製完成（後端類圖表還在畫的話，顯示「等待圖表完成…」）。
- 匯出 PDF：選存檔位置（預設和 md 同名），呼叫 WebView2 `PrintToPdf`，A4，預設邊距，含背景色。

## 7b. 畫面

```
┌ architecture.md — D:\docs\project ─────────────────── ─ ☐ ✕ ┐
│ ← →  [目錄] [開啟]                  ☾  [列印] [匯出 PDF]      │  工具列
├────────────┬──────────────────────────────────────────────────┤
│ 目錄       │ 1 系統架構                                        │
│ ▌1 系統架構│ 內文…… 連到 deploy.md（點了在同視窗切換）         │
│   1.1 資料流│ ┌ Mermaid 圖 ─────────────────────────┐          │
│   1.2 模組 │ │ Client → Gateway → Worker            │          │
│ 2 效能模型 │ └──────────────────────────────────────┘          │
│ 3 時序     │ ┌ ⚠ PlantUML 圖無法顯示：找不到 Java ─┐          │
│            │ │ 安裝說明 · 開啟設定檔 · 顯示原始碼 ▾ │          │
│            │ └──────────────────────────────────────┘          │
│            │        T(n) = Σ cᵢ · log n   （KaTeX）            │
│            │ ┌ ⟳ D2 圖繪製中… ┐                               │
├────────────┴──────────────────────────────────────────────────┤
│ 已於 14:32 自動重新整理                  圖表 5/6 完成 · 1,284 字 │  狀態列
└───────────────────────────────────────────────────────────────┘
```

- 標題列：檔名 + 所在資料夾。
- 工具列（左）：上一頁、下一頁、目錄開關、開啟檔案；（右）主題切換、列印、匯出 PDF。
- 目錄：依標題層級縮排，捲動時高亮目前所在的章節；點擊跳到該處；寬度可拖曳，狀態記住。
- 圖表三種狀態：繪製中（虛線框 + 轉圈）、完成（SVG，外框細線）、錯誤或缺工具（黃色提示框，可展開原始碼）。
- 狀態列：最近一次自動重新整理的時間、圖表完成數、字數。
- 沒有開檔時：視窗中央顯示「拖放 .md 檔到這裡，或按 Ctrl+O 開啟」，下方列出最近開過的檔案。
- 列印或匯出時若還有圖表在畫：對話框顯示「等待 1 張圖表完成…」，可選「不等了，直接輸出」。
- 匯出 PDF 完成：右下角短暫提示「已匯出 architecture.pdf」，附「開啟」和「顯示於資料夾」。

## 7a. 審閱後補充的決定（標記為「我的決定」的都可以改）

1. **文件內連結**（我的決定）
   - `#標題`：在同一頁捲動到該位置。
   - 指向其他 `.md` 的相對連結（含 `#錨點`）：在**同一個視窗**換成該檔，支援「上一頁／下一頁」（Alt+←／Alt+→、滑鼠側鍵）。檔案監看和圖片存取範圍跟著換到新檔。
   - 指向其他本機檔案（非 md）：用系統預設程式開啟。
2. **TikZ**（我的決定）
   - 區塊內容可以是單純的 `tikzpicture` 內容，也可以在 `\begin{tikzpicture}` 前面放自己的前言（`\usetikzlibrary`、`\usepackage{pgfplots}` 等），程式會把前言移到 `\begin{document}` 之前。
   - 包裝範本預設載入 `tikz`、`pgfplots`、`xeCJK`（字型用 Microsoft JhengHei，可在設定裡改）。
   - 編譯：優先用 `xelatex -no-pdf` 產生 `.xdv` 再 `dvisvgm`，這樣中文標籤可以正常顯示。沒有 xelatex 時才退回 `latex` → `.dvi` → `dvisvgm`（這時不支援中文）。
3. **外部工具的沙箱**（我的決定，配合「不連網」反目標）
   - PlantUML：設定安全模式為 ALLOWLIST，允許 `!include` 讀取文件所在資料夾內的檔案，禁止 `!includeurl` 和任何網址。
   - LaTeX：一律加 `-no-shell-escape`。
   - 所有外部工具的工作目錄設為一個暫存資料夾，PlantUML 的 include 路徑另外指向文件所在資料夾。
   - **TikZ（使用者決定，2026-12-14）**：TeX 是完整的程式語言，黑名單擋不完讀檔與網路路徑（Windows 上的 `//host/…` 會洩漏 NTLM 認證）。因此：
     - **預設關閉**：文件含 TikZ 時，每張 TikZ 圖先顯示同意提示框「這份文件含 TikZ。編譯時會執行 TeX，可能讀取檔案或網路路徑。要執行嗎？」，按鈕「執行一次」、「這份文件一律允許」、「不要」（預設）。「一律允許」以文件絕對路徑記在設定檔 `tikz_trusted_docs`。
     - **允許清單**：只接受已知的繪圖指令與環境（`\draw`、`\node`、`\path`、`\fill`、`\foreach`、`\usetikzlibrary` 等），其他控制序列、`%`、`\def` 類定義、`table`／`file` 選項一律拒絕，提示「TikZ 原始碼含不允許的指令：…」。
     - 仍保留 `openin_any=p`／`openout_any=p` 與 `-no-shell-escape` 作為最後一層。
     - **安全邊界是同意提示**：允許清單掃描的是未展開的 TeX 原始碼，無法證明完整，屬於「盡力而為」的第二層防護；使用者按下同意後才會執行 TeX。
4. **功能範圍**（我的決定）：第 2 節列出的就是全部範圍。MPE 的其他擴充（`[TOC]`、`@import`、emoji 短碼、`==標記==`、上下標、提示框、wiki 連結）這一版不做。
5. **圖片範圍**（我的決定，取代第 7 節「限制在文件所在資料夾」）：允許**這份文件實際引用到的**本機圖片，不論位在哪個資料夾。Rust 在解析時收集文件內的圖片路徑，只開放這些檔案給前端讀取，其他檔案一律拒絕。
6. **1 秒的定義**（我的決定）：在一般筆電上，冷啟動到視窗出現並顯示一份 300 行左右、文字為主的文件，不超過 1 秒。圖表函式庫（Mermaid、Vega、viz.js、WaveDrom、KaTeX）改為文件用到時才載入。
7. **發佈**（我的決定）：NSIS 安裝檔，裝在使用者自己的帳號底下（不需要系統管理員權限），安裝時註冊 `.md`／`.markdown` 檔案關聯。暫不做程式碼簽章（SmartScreen 會出現警告）。CI 平時只建置並上傳成品；推送 `v*` 標籤時自動建立 GitHub Release 並附上安裝檔。

## 8. 測試策略

- Rust 單元測試：
  - 各語言標籤會產生正確的佔位元素。
  - 消毒會移除 script 和事件屬性。
  - 外部工具找不到時回傳「缺工具」錯誤，而不是 panic。
  - pikchr 能產生 SVG。
  - 快取命中。
- Rust 整合測試：有 Java、d2、TeX 時實際繪圖；沒有時標記略過（以環境偵測決定，不讓 CI 失敗）。
- 前端測試（Vitest + jsdom）：佔位元素會被替換，圖表錯誤會顯示錯誤框。Mermaid 等需要真實版面的部分在手動驗收時確認。
- 手動驗收：準備一份 `samples/showcase.md`，涵蓋所有語法，實際打開、列印、匯出 PDF 檢查。

## 9. GitHub

- Repo：`md-viewer`，私人。
- 包含 README（功能、安裝外部工具的說明）、MIT 授權（我的選擇，可改）、GitHub Actions（push 和 PR 時在 Windows 上跑測試和建置）。

## 10. 留給實作者決定

- 各函式庫的確切版本（取當下最新穩定版）。
- 介面細節：工具列按鈕、目錄樣式、色彩。
- 設定畫面的形式：第一版可以只是一個 JSON 設定檔，加上選單項目「開啟設定檔」。
