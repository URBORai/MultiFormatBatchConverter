# 多格式批次轉檔工具 (MultiFormatBatchConverter)

這是一個使用 **Rust (`eframe` / `egui`)** 開發的多格式批次轉檔桌面工具，支援圖片、簡報、文件與 PDF 的批次轉換與格式升級。

## ✨ 主要功能特色

1. **多類別與多模式來源**
   - 支援 **資料夾模式**（遞迴掃描子資料夾）與 **選取檔案模式**（手動複選）。
   - 支援 **拖曳加入 (Drag & Drop)**：拖曳資料夾自動切換為資料夾模式；拖曳檔案自動切換為選取檔案模式並自動辨識來源類別。
   - 支援四大類別：
     - **圖片**：`png`, `jpg`, `jpeg`, `webp`, `bmp`, `tiff`, `gif`, `ico`
     - **簡報**：`pptx`, `ppt`, `odp`, `ppsx`
     - **PDF**：`pdf`
     - **文件**：`docx`, `doc`, `odt`, `rtf`, `txt`
2. **1:1 無損與最高畫質輸出**
   - **圖片互轉**：PNG / BMP / TIFF / WebP / ICO 採 1:1 無損輸出；JPG / JPEG 鎖定品質 `100` 最高畫質。
   - **圖片轉 PDF**：採用純 Rust Zlib（`/Filter /FlateDecode`）1:1 無損壓縮原始像素寫入 PDF，零失真。
3. **簡報／文件轉檔與舊版升級**
   - 自動偵測本機 **LibreOffice (`soffice`)**；若未安裝，於 Windows 上自動改用 **Microsoft Office COM**（PowerPoint / Word）進行轉換。
   - 內建「特殊功能：舊版檔案自動升級模式」，可將早期舊格式（`.ppt`/`.pps`/`.odp` → `.pptx`、`.doc`/`.odt`/`.rtf` → `.docx`）批次升級。
4. **多核心效能設定**
   - 提供「設定」視窗（安靜 25%、平衡 50%、效能 75%、滿速 100% 與核心數滑桿）。
   - 圖片處理與 LibreOffice（自動隔離獨立設定檔目錄）可多核並行；Microsoft Office COM 自動互斥確保穩定。
5. **友善介面與偏好記憶**
   - 內建「使用教學」步驟導覽視窗與欄位註解。
   - 支援字體大小縮放（`10 ~ 20 pt`）與響應式防裁切排版。
   - 支援 **深色／淺色主題切換** 與 **彩虹漸層進度條**。
   - 自動將輸出資料夾、字體大小、核心數、舊版升級模式與主題設定儲存至 `MultiFormatSettings.json`。

## 🚀 如何使用

### Windows 使用者
前往 [Releases](https://github.com/URBORai/MultiFormatBatchConverter/releases/tag/v1.0.0) 下載 `MultiFormatBatchConverter.exe`，雙擊即可執行。
> 若需轉換簡報（PPT/PPTX）或文件（DOC/DOCX）格式，請確認電腦已安裝 LibreOffice 或 Microsoft Office；純圖片互轉與圖片轉 PDF 無需額外安裝任何軟體。

## 🛠️ 從原始碼編譯 (Linux 交叉編譯 Windows `.exe`)

```bash
rustup target add x86_64-pc-windows-msvc
cargo install cargo-xwin
cargo xwin build --release --target x86_64-pc-windows-msvc
```

## 📁 專案架構
- `src/main.rs`：程式進入點、視窗拖曳設定與內嵌圖示
- `src/app.rs`：`egui` 響應式介面、導覽視窗、深淺色主題與彩虹進度條
- `src/engine.rs`：多執行緒轉檔引擎（純 Rust 圖片／無損 PDF、LibreOffice 與 MS Office COM）
- `src/formats.rs`：支援類別、副檔名與舊版升級對應表
- `src/settings.rs`：`MultiFormatSettings.json` 設定讀寫
- `build.rs` / `assets/`：Windows PE 圖示資源編譯設定
