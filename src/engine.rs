use crate::formats::{upgrade_target_ext, Category, SourceMode};
use image::ImageFormat;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use walkdir::WalkDir;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[derive(Debug, Clone)]
pub struct BatchConfig {
    pub source_mode: SourceMode,
    pub source_category: Category,
    pub source_format_filter: String, // "全部" or extension without dot
    pub source_folder: PathBuf,
    pub source_files: Vec<PathBuf>,
    pub target_category: Category,
    pub target_format: String,
    pub upgrade_mode: bool,
    pub output_dir: PathBuf,
    pub custom_name: String,
}

#[derive(Debug, Clone)]
pub enum EngineEvent {
    Log(String),
    Progress { done: usize, total: usize },
    Status(String),
    Finished { success: usize, skipped: usize, failed: usize, cancelled: bool },
}

pub fn collect_source_files(cfg: &BatchConfig) -> Vec<PathBuf> {
    let allowed_exts: Vec<String> = if cfg.source_format_filter == "全部" {
        cfg.source_category
            .extensions()
            .iter()
            .map(|s| s.to_string())
            .collect()
    } else {
        vec![cfg.source_format_filter.to_ascii_lowercase()]
    };

    let matches_ext = |p: &Path| -> bool {
        p.extension()
            .and_then(|e| e.to_str())
            .map(|e| allowed_exts.iter().any(|a| a.eq_ignore_ascii_case(e)))
            .unwrap_or(false)
    };

    match cfg.source_mode {
        SourceMode::Folder => {
            if !cfg.source_folder.is_dir() {
                return Vec::new();
            }
            WalkDir::new(&cfg.source_folder)
                .into_iter()
                .filter_map(|e| e.ok())
                .map(|e| e.into_path())
                .filter(|p| p.is_file() && matches_ext(p))
                .collect()
        }
        SourceMode::Files => cfg
            .source_files
            .iter()
            .filter(|p| p.is_file() && matches_ext(p))
            .cloned()
            .collect(),
    }
}

pub fn run_batch(cfg: BatchConfig, stop: Arc<AtomicBool>, tx: Sender<EngineEvent>) {
    let files = collect_source_files(&cfg);
    let total = files.len();

    if total == 0 {
        let _ = tx.send(EngineEvent::Log("找不到符合條件的來源檔案。".to_string()));
        let _ = tx.send(EngineEvent::Finished {
            success: 0,
            skipped: 0,
            failed: 0,
            cancelled: false,
        });
        return;
    }

    if let Err(e) = std::fs::create_dir_all(&cfg.output_dir) {
        let _ = tx.send(EngineEvent::Log(format!("無法建立輸出資料夾: {e}")));
        let _ = tx.send(EngineEvent::Finished {
            success: 0,
            skipped: 0,
            failed: total,
            cancelled: false,
        });
        return;
    }

    let _ = tx.send(EngineEvent::Log(format!("共掃描到 {total} 個檔案，準備開始轉檔...")));

    let mut success = 0usize;
    let mut skipped = 0usize;
    let mut failed = 0usize;

    for (idx, src) in files.iter().enumerate() {
        if stop.load(Ordering::SeqCst) {
            let _ = tx.send(EngineEvent::Log("使用者已停止轉檔。".to_string()));
            let _ = tx.send(EngineEvent::Finished {
                success,
                skipped,
                failed,
                cancelled: true,
            });
            return;
        }

        let _ = tx.send(EngineEvent::Status(format!(
            "處理中 ({}/{})...",
            idx + 1,
            total
        )));

        let src_ext = src
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        let target_ext = if cfg.upgrade_mode {
            match upgrade_target_ext(&src_ext) {
                Some(up) => up.to_string(),
                None => {
                    skipped += 1;
                    let _ = tx.send(EngineEvent::Log(format!(
                        "[略過] {}（非舊版格式）",
                        src.display()
                    )));
                    let _ = tx.send(EngineEvent::Progress {
                        done: idx + 1,
                        total,
                    });
                    continue;
                }
            }
        } else {
            cfg.target_format.to_ascii_lowercase()
        };

        if src_ext == target_ext {
            skipped += 1;
            let _ = tx.send(EngineEvent::Log(format!(
                "[略過] {}（來源與目標格式相同）",
                src.display()
            )));
            let _ = tx.send(EngineEvent::Progress {
                done: idx + 1,
                total,
            });
            continue;
        }

        let out_path = build_output_path(&cfg, src, &target_ext, idx, total);
        if let Some(parent) = out_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        match convert_one(src, &out_path, cfg.source_category, &target_ext) {
            Ok(()) => {
                success += 1;
                let _ = tx.send(EngineEvent::Log(format!(
                    "[成功] {} -> {}",
                    src.file_name().and_then(|n| n.to_str()).unwrap_or(""),
                    out_path.display()
                )));
            }
            Err(err) => {
                failed += 1;
                let _ = tx.send(EngineEvent::Log(format!(
                    "[失敗] {} - 原因: {err}",
                    src.display()
                )));
            }
        }

        let _ = tx.send(EngineEvent::Progress {
            done: idx + 1,
            total,
        });
    }

    let _ = tx.send(EngineEvent::Finished {
        success,
        skipped,
        failed,
        cancelled: false,
    });
}

fn build_output_path(
    cfg: &BatchConfig,
    src: &Path,
    target_ext: &str,
    idx: usize,
    total: usize,
) -> PathBuf {
    let out_dir = match cfg.source_mode {
        SourceMode::Folder => {
            if let Some(parent) = src.parent() {
                if let Ok(rel) = parent.strip_prefix(&cfg.source_folder) {
                    if rel.as_os_str().is_empty() {
                        cfg.output_dir.clone()
                    } else {
                        cfg.output_dir.join(rel)
                    }
                } else {
                    cfg.output_dir.clone()
                }
            } else {
                cfg.output_dir.clone()
            }
        }
        SourceMode::Files => cfg.output_dir.clone(),
    };

    let custom = cfg.custom_name.trim();
    let base_stem = if custom.is_empty() {
        src.file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("output")
            .to_string()
    } else if total > 1 {
        format!("{custom}_{}", idx + 1)
    } else {
        custom.to_string()
    };

    let mut candidate = out_dir.join(format!("{base_stem}.{target_ext}"));
    let mut counter = 1usize;
    while candidate.exists() {
        candidate = out_dir.join(format!("{base_stem} ({counter}).{target_ext}"));
        counter += 1;
    }
    candidate
}

fn convert_one(
    src: &Path,
    dst: &Path,
    src_cat: Category,
    target_ext: &str,
) -> Result<(), String> {
    let is_target_image = Category::Image
        .extensions()
        .iter()
        .any(|e| e.eq_ignore_ascii_case(target_ext));

    // 1. Image -> Image (Pure Rust)
    if src_cat == Category::Image && is_target_image {
        return convert_image_to_image(src, dst, target_ext);
    }

    // 2. Image -> PDF (Pure Rust)
    if src_cat == Category::Image && target_ext == "pdf" {
        return convert_image_to_pdf(src, dst);
    }

    // 3. Presentation / Document -> Presentation / Document / PDF / Image
    if matches!(src_cat, Category::Presentation | Category::Document) {
        if let Some(soffice) = find_libreoffice() {
            return convert_with_libreoffice(&soffice, src, dst, target_ext);
        }
        #[cfg(windows)]
        {
            return convert_with_ms_office_com(src, dst, src_cat, target_ext);
        }
        #[cfg(not(windows))]
        {
            return Err("找不到 LibreOffice (soffice)，無法轉換簡報或文件。".to_string());
        }
    }

    // 4. PDF -> Image / Document
    if src_cat == Category::Pdf {
        if let Some(soffice) = find_libreoffice() {
            return convert_with_libreoffice(&soffice, src, dst, target_ext);
        }
        return Err("轉換 PDF 需安裝 LibreOffice (soffice)。".to_string());
    }

    Err(format!("不支援此格式組合 (目標: {target_ext})"))
}

fn convert_image_to_image(src: &Path, dst: &Path, target_ext: &str) -> Result<(), String> {
    let img = image::open(src).map_err(|e| format!("讀取圖片失敗: {e}"))?;
    let fmt = match target_ext {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::WebP,
        "bmp" => ImageFormat::Bmp,
        "tiff" => ImageFormat::Tiff,
        "gif" => ImageFormat::Gif,
        "ico" => ImageFormat::Ico,
        _ => return Err(format!("不支援的圖片格式: {target_ext}")),
    };

    if matches!(fmt, ImageFormat::Jpeg | ImageFormat::Bmp) {
        img.to_rgb8()
            .save_with_format(dst, fmt)
            .map_err(|e| format!("寫入圖片失敗: {e}"))
    } else {
        img.save_with_format(dst, fmt)
            .map_err(|e| format!("寫入圖片失敗: {e}"))
    }
}

/// Pure-Rust single-image PDF 1.4 writer embedding JPEG stream.
fn convert_image_to_pdf(src: &Path, dst: &Path) -> Result<(), String> {
    let img = image::open(src).map_err(|e| format!("讀取圖片失敗: {e}"))?;
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();

    let mut jpg_bytes = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg_bytes, 90);
    enc.encode_image(&rgb)
        .map_err(|e| format!("編碼 JPEG 失敗: {e}"))?;

    let mut pdf = Vec::new();
    let mut offsets = Vec::new();

    pdf.extend_from_slice(b"%PDF-1.4\n");

    offsets.push(pdf.len());
    pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

    offsets.push(pdf.len());
    pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");

    offsets.push(pdf.len());
    let page_obj = format!(
        "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>\nendobj\n"
    );
    pdf.extend_from_slice(page_obj.as_bytes());

    offsets.push(pdf.len());
    let img_header = format!(
        "4 0 obj\n<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
        jpg_bytes.len()
    );
    pdf.extend_from_slice(img_header.as_bytes());
    pdf.extend_from_slice(&jpg_bytes);
    pdf.extend_from_slice(b"\nendstream\nendobj\n");

    let content_stream = format!("q\n{w} 0 0 {h} 0 0 cm\n/Im0 Do\nQ\n");
    offsets.push(pdf.len());
    let content_obj = format!(
        "5 0 obj\n<< /Length {} >>\nstream\n{content_stream}endstream\nendobj\n",
        content_stream.len()
    );
    pdf.extend_from_slice(content_obj.as_bytes());

    let xref_pos = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n", offsets.len() + 1).as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for off in offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n"
        )
        .as_bytes(),
    );

    let mut f = std::fs::File::create(dst).map_err(|e| format!("建立 PDF 失敗: {e}"))?;
    f.write_all(&pdf).map_err(|e| format!("寫入 PDF 失敗: {e}"))?;
    Ok(())
}

fn find_libreoffice() -> Option<PathBuf> {
    #[cfg(windows)]
    let candidates = [
        r"C:\Program Files\LibreOffice\program\soffice.exe",
        r"C:\Program Files (x86)\LibreOffice\program\soffice.exe",
    ];
    #[cfg(not(windows))]
    let candidates = ["/usr/bin/soffice", "/usr/local/bin/soffice"];

    for c in candidates {
        let p = PathBuf::from(c);
        if p.exists() {
            return Some(p);
        }
    }

    let bin = if cfg!(windows) { "soffice.exe" } else { "soffice" };
    if Command::new(bin)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
    {
        return Some(PathBuf::from(bin));
    }
    None
}

fn convert_with_libreoffice(
    soffice: &Path,
    src: &Path,
    dst: &Path,
    target_ext: &str,
) -> Result<(), String> {
    let tmp_dir = std::env::temp_dir().join(format!(
        "mfbc_lo_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;

    let mut cmd = Command::new(soffice);
    cmd.args(["--headless", "--convert-to", target_ext, "--outdir"])
        .arg(&tmp_dir)
        .arg(src)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    cmd.creation_flags(0x08000000);

    let out = cmd
        .output()
        .map_err(|e| format!("無法執行 LibreOffice: {e}"))?;

    if !out.status.success() {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        let msg = String::from_utf8_lossy(&out.stderr);
        return Err(format!("LibreOffice 轉檔失敗: {msg}"));
    }

    let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("output");
    let produced = tmp_dir.join(format!("{stem}.{target_ext}"));
    if !produced.exists() {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return Err("LibreOffice 未產生輸出檔案".to_string());
    }

    let move_res = std::fs::rename(&produced, dst).or_else(|_| {
        std::fs::copy(&produced, dst)?;
        std::fs::remove_file(&produced)
    });
    let _ = std::fs::remove_dir_all(&tmp_dir);
    move_res.map_err(|e| format!("搬移輸出檔案失敗: {e}"))
}

#[cfg(windows)]
fn convert_with_ms_office_com(
    src: &Path,
    dst: &Path,
    src_cat: Category,
    target_ext: &str,
) -> Result<(), String> {
    let src_s = src.to_string_lossy().replace('\'', "''");
    let dst_s = dst.to_string_lossy().replace('\'', "''");

    let script = match src_cat {
        Category::Presentation => {
            let pp_fmt = match target_ext {
                "pptx" => 24, // ppSaveAsOpenXMLPresentation
                "pdf" => 32,  // ppSaveAsPDF
                "png" => 18,  // ppSaveAsPNG
                "jpg" | "jpeg" => 17,
                _ => return Err(format!("Microsoft PowerPoint 不支援轉為 {target_ext}")),
            };
            format!(
                "$app = New-Object -ComObject PowerPoint.Application; \
                 $pres = $app.Presentations.Open('{src_s}', $true, $false, $false); \
                 $pres.SaveAs('{dst_s}', {pp_fmt}); \
                 $pres.Close(); $app.Quit();"
            )
        }
        Category::Document => {
            let wd_fmt = match target_ext {
                "docx" => 16, // wdFormatDocumentDefault
                "pdf" => 17,  // wdFormatPDF
                "rtf" => 6,
                "txt" => 2,
                _ => return Err(format!("Microsoft Word 不支援轉為 {target_ext}")),
            };
            format!(
                "$app = New-Object -ComObject Word.Application; \
                 $app.Visible = $false; \
                 $doc = $app.Documents.Open('{src_s}', $false, $true); \
                 $doc.SaveAs([ref]'{dst_s}', [ref]{wd_fmt}); \
                 $doc.Close($false); $app.Quit();"
            )
        }
        _ => return Err("找不到 LibreOffice，無法處理此類型檔案".to_string()),
    };

    let out = Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .creation_flags(0x08000000)
        .output()
        .map_err(|e| format!("無法呼叫 PowerShell / Office COM: {e}"))?;

    if !out.status.success() || !dst.exists() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("Office COM 轉檔失敗（請確認已安裝 LibreOffice 或 Microsoft Office）: {err}"));
    }
    Ok(())
}
