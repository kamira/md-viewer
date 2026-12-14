# md-viewer 範例文件

這份文件把支援的語法各示範一次。需要外部工具的圖表（PlantUML、D2、TikZ）在沒有安裝工具時，會在原位顯示安裝提示。

## 段落與行內樣式

**粗體**、*斜體*、~~刪除線~~、`行內程式碼`，以及自動連結 https://github.com/kamira/md-viewer 。
這裡有一個註腳[^note]。

[^note]: 註腳內容放在文件結尾。

- [另一份文件的「段落」章節](second.md#段落)
- [專案網頁（外部連結）](https://github.com/kamira/md-viewer)
- [回到圖片](#圖片)

## 清單與表格

- [x] 已完成的工作
- [ ] 尚未完成的工作

| 語法 | 繪製位置 | 需要外部工具 |
|:---|:---:|---:|
| Mermaid | 前端 | 否 |
| PlantUML | 後端 | 是 |

> 引用區塊。

## 程式碼

```rust
fn main() {
    println!("你好，md-viewer");
}
```

## 圖片

相對路徑圖片：

![測試圖片](../docs/test-image.png)

## 數學式

行內數學式 $E = mc^2$ 與 $\sum_{i=1}^{n} i = \frac{n(n+1)}{2}$。

$$
\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}
$$

```math
\begin{pmatrix} a & b \\ c & d \end{pmatrix}
```

## Mermaid

```mermaid
flowchart LR
    A[開啟檔案] --> B{有圖表?}
    B -->|是| C[繪製]
    B -->|否| D[顯示]
    C --> D
```

## Vega-Lite

```vega-lite
{
  "$schema": "https://vega.github.io/schema/vega-lite/v6.json",
  "data": {"values": [{"月": "一", "數量": 3}, {"月": "二", "數量": 7}, {"月": "三", "數量": 5}]},
  "width": 240,
  "height": 150,
  "mark": "bar",
  "encoding": {
    "x": {"field": "月", "type": "nominal", "sort": null, "axis": {"labelAngle": 0}},
    "y": {"field": "數量", "type": "quantitative"}
  }
}
```

## Vega

```vega
{
  "$schema": "https://vega.github.io/schema/vega/v6.json",
  "width": 200,
  "height": 120,
  "data": [{"name": "t", "values": [{"x": "A", "y": 28}, {"x": "B", "y": 55}, {"x": "C", "y": 43}]}],
  "scales": [
    {"name": "x", "type": "band", "domain": {"data": "t", "field": "x"}, "range": "width", "padding": 0.2},
    {"name": "y", "domain": {"data": "t", "field": "y"}, "range": "height", "nice": true}
  ],
  "axes": [{"orient": "bottom", "scale": "x"}, {"orient": "left", "scale": "y"}],
  "marks": [
    {
      "type": "rect",
      "from": {"data": "t"},
      "encode": {
        "enter": {
          "x": {"scale": "x", "field": "x"},
          "width": {"scale": "x", "band": 1},
          "y": {"scale": "y", "field": "y"},
          "y2": {"scale": "y", "value": 0},
          "fill": {"value": "steelblue"}
        }
      }
    }
  ]
}
```

## WaveDrom

```wavedrom
{ signal: [
  { name: "clk",  wave: "p......" },
  { name: "data", wave: "x.34.5x", data: ["位址", "資料", "回應"] },
  { name: "req",  wave: "0.1..0." }
]}
```

## GraphViz

```dot
digraph G {
  rankdir=LR;
  Markdown -> HTML -> 畫面;
  HTML -> PDF;
}
```

## Pikchr

```pikchr
box "Markdown" fit
arrow
box "HTML" fit
arrow
box "PDF" fit
```

## PlantUML

```plantuml
@startuml
actor 使用者
使用者 -> "md-viewer" : 開啟文件
"md-viewer" --> 使用者 : 顯示預覽
@enduml
```

## D2

```d2
使用者 -> md-viewer: 開啟
md-viewer -> 磁碟: 讀取
```

## TikZ

TikZ 會執行 TeX，所以第一次顯示前會先詢問。

```tikz
\begin{tikzpicture}
  \draw[->] (0,0) -- (4,0) node[right] {$x$};
  \draw[->] (0,0) -- (0,3) node[above] {$y$};
  \draw[blue, thick, domain=0:3.4] plot (\x,{\x*\x/4});
  \node[draw, rounded corners] at (2.5,2.5) {拋物線};
  \foreach \x in {1,2,3} \fill (\x,0) circle (1pt);
\end{tikzpicture}
```

## 可摺疊內容

<details>
<summary>點一下展開</summary>

摺疊區塊裡也可以寫 **Markdown** 與數學式 $a^2 + b^2 = c^2$。

</details>

## 安全性

下一行是一段腳本。它會被移除，不會執行，畫面上也看不到：

<script>alert(1)</script>

如果沒有跳出任何對話框，就代表正常。
