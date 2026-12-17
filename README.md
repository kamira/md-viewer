<p align="center"><img src="src-tauri/icons/128x128.png" width="96" height="96" alt="md-viewer 圖示"></p>

# md-viewer

輕量、完全離線的唯讀 Markdown 檢視器，用 Rust（Tauri 2）打造。雙擊 `.md` 就能開啟，多份文件用分頁並排，支援多種圖表語法與 LaTeX 數學式，可以直接列印或匯出 PDF。介面有繁體中文與英文。

## 安裝

到 [GitHub Releases](https://github.com/kamira/md-viewer/releases) 下載 `md-viewer_<版本>_x64-setup.exe` 執行。

- 安裝在目前使用者帳號下，**不需要系統管理員權限**。
- 安裝時會註冊 `.md` 與 `.markdown` 的檔案關聯。
- 安裝檔**沒有程式碼簽章**，Windows SmartScreen 會出現警告。確認檔案是從本專案的 Releases 下載的之後，按「其他資訊」→「仍要執行」。
- 需要 WebView2（Windows 11 已內建）。

## 功能

- **分頁**：所有文件都在同一個視窗裡，一份文件一個分頁。下列方式開啟的檔案都會成為新分頁；已經開著的檔案不會重複開啟，而是切換到它的分頁：
  - 在檔案總管雙擊 `.md`，或從命令列開啟：程式已在執行時，檔案交給原本的視窗開成分頁，並把視窗帶到最前面（不會再開新視窗）
  - 把一個或多個檔案拖放到視窗
  - 選單「檔案」→「開啟…」（Ctrl+O）或「開啟最近的檔案」
  - 點文件裡指向另一份 Markdown 的連結

  分頁上的 ✕ 或滑鼠中鍵關閉分頁。關掉最後一個分頁時視窗不會關閉，而是顯示最近的檔案。分頁太多時分頁列可以左右捲動。
- **一般 Markdown**：GFM（表格、任務清單、刪除線、自動連結、註腳）、程式碼語法上色、相對路徑圖片（Markdown `![](路徑)` 或 HTML `<img src="路徑">` 都可以）
- **數學式**：KaTeX，支援 `$…$`、`$$…$$` 與 ` ```math ` 區塊
- **圖表**（用 fenced code block 的語言標籤辨識，不分大小寫）：

  | 語言標籤 | 繪製方式 | 需要另外安裝 |
  |---|---|---|
  | `mermaid` | mermaid.js | — |
  | `vega`、`vega-lite` | vega-embed（只能用寫在文件裡的資料） | — |
  | `wavedrom` | WaveDrom | — |
  | `dot`、`graphviz` | viz.js（WebAssembly） | — |
  | `pikchr` | Pikchr（內建於程式） | — |
  | `plantuml`、`puml` | PlantUML | Java + `plantuml.jar` |
  | `d2` | D2 | `d2` |
  | `tikz` | xelatex（或 latex）+ dvisvgm | TeX Live 或 MiKTeX |

- **段落的上一頁／下一頁**：每個分頁各自記錄你在文件裡跳過的段落（點目錄、點文件內的 `#錨點` 連結）。工具列的 ←／→、Alt+←／Alt+→ 或滑鼠側鍵，在這個分頁跳過的段落之間來回；到頭或到尾時按鈕會變灰。檔案存檔重新載入後記錄仍保留，標題已不存在的段落改回到原本的捲動位置。
- **目錄**：左側目錄可以整個隱藏、可以調整寬度，捲動時高亮目前章節。底下有子標題的項目可以個別收合（點旁邊的三角形，或在目錄項目上按 ← 收合、→ 展開）；目前章節被收起來時，高亮落在看得到的上層標題。收合狀態不保存，每次開啟文件都是全部展開。
- **選單列**：視窗上方的「檔案」「檢視」「說明」三個選單（見下方[選單](#選單)）
- **介面語言**：繁體中文或英文，預設跟隨系統（系統語言是中文時用繁體中文，其他用英文）。在「檢視」→「語言」切換，立即生效並存入[設定檔](#設定檔)的 `language`。文件本身的文字不會被翻譯。
- **主題**：淺色／深色／跟隨系統，從工具列的主題按鈕或「檢視」→「主題」切換
- **自動重新整理**：檔案存檔後自動重新讀取並保留捲動位置；不在前面的分頁等切換過去時才重新讀取
- **列印與 PDF**：只輸出目前的分頁。列印走系統列印對話框；匯出 PDF 直接存檔（Windows 使用 WebView2，圖表不會跨頁切開）

每種語法的範例在 [samples/showcase.md](samples/showcase.md)，用 md-viewer 開啟就能看到效果。

## 選單

| 選單 | 項目 |
|---|---|
| 檔案(F) | 開啟…、開啟最近的檔案（最多 10 個，可清除清單）、列印…、匯出 PDF…、關閉分頁、結束 |
| 檢視(V) | 目錄（顯示／隱藏）、主題（跟隨系統／淺色／深色）、語言（跟隨系統／繁體中文／English） |
| 說明(H) | 快捷鍵、專案網頁、關於 md-viewer（顯示版本） |

按一下選單名稱，或按 Alt 進入選單列、Alt+底線字母直接開啟該選單。方向鍵在選單內與選單間移動，Enter／空白鍵執行，Esc 關閉。沒有開啟文件時，列印、匯出 PDF 和關閉分頁會變灰。

最近的檔案在開啟選單時從設定檔讀取，每一項先顯示檔名，後面是縮短的資料夾路徑；滑鼠停在上面會顯示完整路徑。點到已經不存在的檔案時會顯示提示，並把它從清單移除。

## 快捷鍵

同一張表也在「說明」→「快捷鍵」。

| 按鍵 | 動作 |
|---|---|
| Ctrl+O | 開啟檔案 |
| Ctrl+P | 列印 |
| Ctrl+Shift+E | 匯出 PDF |
| Ctrl+W | 關閉目前的分頁 |
| Ctrl+Tab／Ctrl+Shift+Tab | 下一個／上一個分頁 |
| Alt+←／Alt+→、滑鼠側鍵 | 這個分頁跳過的段落：上一頁／下一頁 |
| F5、Ctrl+R | 重新讀取目前的檔案 |
| Alt | 進入選單列 |
| Alt+F／Alt+V／Alt+H | 開啟「檔案」／「檢視」／「說明」選單 |
| ←／→（焦點在分頁列） | 切換分頁（Home／End 到第一個／最後一個） |
| ←／→（焦點在目錄項目） | 收合／展開子標題 |

## 外部工具（選用）

PlantUML、D2 和 TeX **要自己另外安裝**，只有用到對應的圖表時才需要。缺少工具時，該張圖的位置會顯示安裝提示，其餘內容照常顯示。

- **PlantUML**：安裝 Java，下載 `plantuml.jar`，在設定檔指定 `tools.plantuml_jar`，或設定環境變數 `PLANTUML_JAR`。Java 依序找設定檔、`JAVA_HOME`、`PATH`。
- **D2**：從 [d2lang.com](https://d2lang.com) 安裝，放在 `PATH` 或在設定檔指定 `tools.d2`。
- **TikZ**：安裝 TeX Live 或 MiKTeX（需含 `xelatex` 與 `dvisvgm`），放在 `PATH` 或在設定檔指定。使用 xelatex 時支援中文標籤；只有 `latex` 時不支援中文。

## 設定檔

位置：`%APPDATA%\md-viewer\settings.json`。缺少工具的提示框裡有「開啟設定檔」按鈕。沒寫的欄位用預設值。

```json
{
  "theme": "system",
  "language": "system",
  "tools": {
    "java": null,
    "plantuml_jar": "C:\\tools\\plantuml.jar",
    "d2": null,
    "xelatex": null,
    "latex": null,
    "dvisvgm": null
  },
  "plantuml_layout": "smetana",
  "tikz_cjk_font": "Microsoft JhengHei",
  "diagram_timeout_secs": 15
}
```

| 欄位 | 說明 |
|---|---|
| `theme` | `system`、`light` 或 `dark` |
| `language` | 介面語言：`system`（跟隨系統）、`zh-TW` 或 `en`；其他值視為 `system`。也可以在「檢視」→「語言」切換 |
| `tools.*` | 各外部工具的完整路徑；`null` 表示自動尋找 |
| `plantuml_layout` | PlantUML 排版引擎，預設 `smetana`（不需要 GraphViz）；空字串表示用 PlantUML 自己的預設 |
| `tikz_cjk_font` | TikZ 中文標籤的字型 |
| `diagram_timeout_secs` | 外部工具每次執行的時間上限（秒） |
| `toc_width`、`toc_visible` | 目錄的寬度與是否顯示 |
| `recent_files` | 最近開啟的檔案（程式自動記錄，最多 10 個） |
| `tikz_trusted_docs` | 按過「這份文件一律允許」的文件；刪掉某一項就會重新詢問 |

## 安全與隱私

- **程式本身不發出任何網路請求**，圖表也不會抓取遠端資源：所有 JS 函式庫都打包在程式裡，PlantUML、D2、TikZ 只呼叫你電腦上的工具。例外是你同意執行的 TikZ：TeX 在限制檔案存取的設定下執行，但文件仍可能嘗試連到網路路徑，所以需要你同意。
- 文件中的 `<script>`、事件屬性與 `javascript:` 連結都會被移除。
- PlantUML 以 ALLOWLIST 安全模式執行（禁止從網址 include）。
- 發行流程：GitHub Actions 的 action 都釘在完整的 commit SHA；建置安裝檔的工作只有唯讀權杖，建立 Release 的工作不執行任何 npm／cargo 程式碼。Release 附有安裝檔的 SHA-256（`SHA256SUMS.txt`），用來確認下載的檔案完整；它和安裝檔由同一個流程上傳，不能證明檔案沒被竄改。
- **TikZ 預設不執行**。TeX 是完整的程式語言，可能讀取檔案或連到網路路徑，所以每份文件都要你同意（「執行一次」、「這份文件一律允許」或「不要」）。另外有指令允許清單，但它只是盡力而為的第二層防護，**同意提示才是安全邊界**：只對你信任的文件按同意。LaTeX 一律關閉 shell-escape。

### 防止文件讓程式卡住或吃光記憶體

下列上限是固定的，不是設定。超過時程式不會直接處理，而是先問你：

| 情況 | 上限 | 超過時 |
|---|---|---|
| HTML 標籤、引用（`>`）、清單等巢狀層數 | 500 層 | 開檔前跳出對話框：「以純文字顯示」（顯示原始文字，不處理 Markdown、HTML、圖片、圖表）或「取消」（新分頁會關閉）。沒有「仍要開啟」：清理 HTML 一旦開始就無法中斷，很深的文件可能要好幾分鐘。之後檔案存檔重新讀取時仍以純文字顯示 |
| HTML 解析後的元素數量與屬性總量 | 元素數不超過 HTML 的位元組數（另加 1 萬個）；所有元素的層數加總不超過每位元組 64（另加 100 萬）；所有屬性的名稱與內容加總不超過 HTML 的位元組數（另加 1 MB） | 和上一列相同的對話框，說明「結構異常龐大」。一般文件遠低於這些上限。它們針對的是讓解析器一再複製格式標籤（例如 `<b>`）與其屬性的文件，這種文件幾 KB 就能展開成幾十 MB；這三項擋下已知的寫法，但不保證每一種放大都會被擋 |
| 單張圖片的檔案大小 | 50 MB | 圖片的位置顯示「圖片太大（…），未載入」與「仍要載入」按鈕，按了才讀取 |
| 一份文件所有圖片的總量 | 300 MB | 超過總量的圖片同樣顯示提示與「仍要載入」。同一個檔案出現幾次就算幾次（每次都會讀一次） |
| 單一圖表的原始碼（所有圖表語言） | 100 KB | 圖表的位置顯示「圖表很大（… KB），繪製時視窗可能暫時沒有回應」與「仍要繪製」按鈕 |

- 列印或匯出 PDF 時，未載入的圖片與未繪製的圖表只印出提示文字，不印按鈕。
- 圖表的上限只看原始碼大小。原始碼很小、但繪製時會展開成大量資料的圖表（例如 Vega 的 `sequence` 轉換產生上億筆資料、很小的 GraphViz 原始碼產生極大的圖）不會被擋下，仍可能讓視窗暫時沒有回應。
- 巢狀層數是用清理 HTML 時同一個解析器計算的（遇到超過上限就停），所以寫在程式碼區塊、註解或屬性裡的標籤不會被誤算，也無法用它們把真正的深度藏起來。元素數量、層數加總與屬性總量也是同一次解析算出來的。
- 同時開好幾個超過上限的檔案時，對話框一個一個問。
- 圖片的上限看的是檔案大小，不是解碼後的像素量：檔案很小、但寬高極大的圖片仍可能讓畫面當掉。

## 已知限制

- TikZ 要同意後才會繪製，而且允許清單只放行已知的寫法，下列常見寫法會被拒絕：
  - 英文單字 `table`、`file`、`image`、`graphics`、`external`、`pic`、`pics`：出現在任何地方都不行，節點文字裡也一樣。
  - 清單以外的指令，例如 `\usepackage`（`tikz`、`pgfplots` 已預先載入）、`\tikzstyle`、`\newcommand`、`\def`、`\definecolor`、`\addlegendentry`。
  - `tikzpicture`、`scope`、`axis`、`pgfonlayer` 以外的環境。
  - 註解（`%`）、`#`（含帶參數的 style）、`^^`、`//`、巨集之間用 `/` 做除法。
  - `[…]` 選項裡的大部分巨集（字型大小、`$…$` 數學式、座標算式裡的變數除外）。
  - `\foreach` 變數名稱不是 `x y z n m p q s a e f g h w`，或清單值不是單純的數字或單字（不能放座標、`red!50`）。
- TikZ 需要 TeX Live 或 MiKTeX 與 dvisvgm；CI 沒有用真正的 TeX 驗證過這條路徑。
- 設定檔壞掉時會改用預設值；程式下次寫入前先把原內容備份成 `settings.json.bad`（只保留一份備份）。
- 文件裡指向其他本機檔案的連結，只有常見的文件與媒體類型（文字、PDF、圖片、影音、Office、壓縮檔等）會直接開啟，其他只在資料夾中顯示。非本機磁碟（例如網路分享）上的檔案不開啟。
- PlantUML、D2、TeX 不隨程式附帶；程式不會替你下載。

## 平台

目前以 Windows 10/11 為主。macOS 與 Linux 可以建置，但「匯出 PDF」會改用系統列印對話框。

## 開發

```
npm ci
npm test
cargo test --manifest-path src-tauri/Cargo.toml
npm run tauri dev
```

推送 `v*` 標籤時，GitHub Actions 會建置安裝檔並建立 Release（打標籤前要先更新 `src-tauri/tauri.conf.json` 的版本號）。

設計文件：

- v0.1：[docs/superpowers/specs/2026-12-14-md-viewer-design.md](docs/superpowers/specs/2026-12-14-md-viewer-design.md)
- v0.2（分頁、段落歷程、目錄收合、選單列、介面語言、圖示）：[docs/superpowers/specs/2026-12-15-tabs-menu-design.md](docs/superpowers/specs/2026-12-15-tabs-menu-design.md)

## 授權

MIT
