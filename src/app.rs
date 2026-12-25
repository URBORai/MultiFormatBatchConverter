use crate::engine::{run_batch, BatchConfig, EngineEvent};
use crate::formats::{Category, SourceMode};
use crate::settings::AppSettings;
use eframe::egui;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

const DEFAULT_FONT_SIZE: f32 = 13.0;

pub struct MultiFormatApp {
    source_mode: SourceMode,
    source_category: Category,
    source_format_filter: String,
    source_folder: String,
    source_files: Vec<PathBuf>,

    target_category: Category,
    target_format: String,
    upgrade_mode: bool,
    output_dir: String,
    custom_name: String,

    font_size: f32,
    max_workers: usize,
    dark_mode: bool,
    show_settings: bool,
    show_guide: bool,
    temp_workers: usize,
    progress: f32,
    status_text: String,
    logs: Vec<String>,
    scroll_to_bottom: bool,

    is_running: bool,
    stop_flag: Arc<AtomicBool>,
    rx: Option<Receiver<EngineEvent>>,
}

impl MultiFormatApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_cjk_fonts(&cc.egui_ctx);
        let saved = AppSettings::load();
        apply_theme(&cc.egui_ctx, saved.dark_mode);
        apply_font_size(&cc.egui_ctx, saved.font_size);

        Self {
            source_mode: SourceMode::Folder,
            source_category: Category::Presentation,
            source_format_filter: "全部".to_string(),
            source_folder: String::new(),
            source_files: Vec::new(),
            target_category: Category::Presentation,
            target_format: "pptx".to_string(),
            upgrade_mode: saved.upgrade_mode,
            output_dir: saved.output_dir,
            custom_name: String::new(),
            font_size: saved.font_size,
            max_workers: saved.max_workers,
            dark_mode: saved.dark_mode,
            show_settings: false,
            show_guide: false,
            temp_workers: saved.max_workers,
            progress: 0.0,
            status_text: "就緒".to_string(),
            logs: Vec::new(),
            scroll_to_bottom: false,
            is_running: false,
            stop_flag: Arc::new(AtomicBool::new(false)),
            rx: None,
        }
    }

    fn pick_source(&mut self) {
        match self.source_mode {
            SourceMode::Folder => {
                if let Some(dir) = rfd::FileDialog::new()
                    .set_title("選擇來源資料夾")
                    .pick_folder()
                {
                    self.source_folder = dir.to_string_lossy().to_string();
                }
            }
            SourceMode::Files => {
                let exts = self.source_category.extensions();
                if let Some(files) = rfd::FileDialog::new()
                    .set_title("選擇來源檔案（可複選）")
                    .add_filter(self.source_category.label(), exts)
                    .pick_files()
                {
                    self.source_files = files;
                }
            }
        }
    }

    fn save_settings(&self) {
        AppSettings {
            output_dir: self.output_dir.clone(),
            font_size: self.font_size,
            max_workers: self.max_workers,
            upgrade_mode: self.upgrade_mode,
            dark_mode: self.dark_mode,
        }
        .save();
    }

    fn pick_output_dir(&mut self) {
        if let Some(dir) = rfd::FileDialog::new()
            .set_title("選擇輸出資料夾")
            .pick_folder()
        {
            self.output_dir = dir.to_string_lossy().to_string();
            self.save_settings();
        }
    }

    fn start(&mut self) {
        let has_source = match self.source_mode {
            SourceMode::Folder => !self.source_folder.trim().is_empty(),
            SourceMode::Files => !self.source_files.is_empty(),
        };
        if !has_source {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Warning)
                .set_title("提示")
                .set_description("請先選擇來源資料夾或來源檔案！")
                .show();
            return;
        }
        if self.output_dir.trim().is_empty() {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Warning)
                .set_title("提示")
                .set_description("請先選擇輸出資料夾！")
                .show();
            return;
        }

        self.logs.clear();
        self.progress = 0.0;
        self.is_running = true;
        self.status_text = "轉檔中...".to_string();
        self.stop_flag.store(false, Ordering::SeqCst);

        let cfg = BatchConfig {
            source_mode: self.source_mode,
            source_category: self.source_category,
            source_format_filter: self.source_format_filter.clone(),
            source_folder: PathBuf::from(&self.source_folder),
            source_files: self.source_files.clone(),
            target_format: self.target_format.clone(),
            upgrade_mode: self.upgrade_mode,
            output_dir: PathBuf::from(&self.output_dir),
            custom_name: self.custom_name.clone(),
            max_workers: self.max_workers,
        };

        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let stop = Arc::clone(&self.stop_flag);
        std::thread::spawn(move || run_batch(cfg, stop, tx));
    }

    fn poll_events(&mut self) {
        let Some(rx) = self.rx.take() else {
            return;
        };
        let mut finished = false;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                EngineEvent::Log(msg) => {
                    self.logs.push(msg);
                    self.scroll_to_bottom = true;
                }
                EngineEvent::Progress { done, total } => {
                    if total > 0 {
                        self.progress = (done as f32) / (total as f32);
                    }
                }
                EngineEvent::Status(s) => {
                    self.status_text = s;
                }
                EngineEvent::Finished {
                    success,
                    skipped,
                    failed,
                    cancelled,
                } => {
                    finished = true;
                    self.is_running = false;
                    self.status_text = if cancelled {
                        "已停止".to_string()
                    } else {
                        format!("完成（成功 {success}、略過 {skipped}、失敗 {failed}）")
                    };
                    self.logs.push(format!("=== {} ===", self.status_text));
                    self.scroll_to_bottom = true;
                }
            }
        }
        if !finished {
            self.rx = Some(rx);
        }
    }

    fn handle_dropped_paths(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() || self.is_running {
            return;
        }
        for path in paths {
            if path.is_dir() {
                self.source_mode = SourceMode::Folder;
                self.source_folder = path.to_string_lossy().to_string();
                self.logs.push(format!("已拖曳指定來源資料夾: {}", path.display()));
                self.scroll_to_bottom = true;
            } else if path.is_file() {
                if self.source_mode != SourceMode::Files {
                    self.source_mode = SourceMode::Files;
                    self.source_files.clear();
                }
                if self.source_files.is_empty() {
                    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                        for cat in [
                            Category::Presentation,
                            Category::Image,
                            Category::Pdf,
                            Category::Document,
                        ] {
                            if cat.extensions().iter().any(|e| e.eq_ignore_ascii_case(ext)) {
                                self.source_category = cat;
                                self.source_format_filter = "全部".to_string();
                                break;
                            }
                        }
                    }
                }
                if !self.source_files.contains(&path) {
                    let name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("")
                        .to_string();
                    self.source_files.push(path);
                    self.logs.push(format!("已拖曳加入檔案: {name}"));
                    self.scroll_to_bottom = true;
                }
            }
        }
    }
}

impl eframe::App for MultiFormatApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        self.handle_dropped_paths(dropped);

        self.poll_events();
        if self.is_running {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }

        // Bottom status bar
        egui::TopBottomPanel::bottom("status_bar").show(ctx, |ui| {
            ui.label(&self.status_text);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
            // 1. 來源 group
            ui.group(|ui| {
                ui.set_width(ui.available_width());
                ui.strong("來源");
                ui.add_space(4.0);

                ui.horizontal_wrapped(|ui| {
                    ui.label("來源模式：");
                    ui.radio_value(
                        &mut self.source_mode,
                        SourceMode::Folder,
                        "資料夾模式（將遞迴掃描並轉換該資料夾內所有支援的檔案）",
                    );
                    ui.radio_value(
                        &mut self.source_mode,
                        SourceMode::Files,
                        "選取檔案模式（僅轉換您手動選擇的特定檔案，支援複選）",
                    );
                });

                ui.horizontal_wrapped(|ui| {
                    ui.label("來源類別：");
                    for cat in [
                        Category::Presentation,
                        Category::Image,
                        Category::Pdf,
                        Category::Document,
                    ] {
                        if ui
                            .radio_value(&mut self.source_category, cat, cat.label())
                            .changed()
                        {
                            self.source_format_filter = "全部".to_string();
                        }
                    }
                });

                ui.horizontal(|ui| {
                    ui.label("來源格式：");
                    egui::ComboBox::from_id_salt("src_fmt")
                        .selected_text(&self.source_format_filter)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.source_format_filter,
                                "全部".to_string(),
                                "全部",
                            );
                            for ext in self.source_category.extensions() {
                                ui.selectable_value(
                                    &mut self.source_format_filter,
                                    (*ext).to_string(),
                                    *ext,
                                );
                            }
                        });
                });

                ui.horizontal(|ui| {
                    let lbl = match self.source_mode {
                        SourceMode::Folder => "來源資料夾：",
                        SourceMode::Files => "來源檔案：　",
                    };
                    ui.label(lbl);
                    let mut display = match self.source_mode {
                        SourceMode::Folder => self.source_folder.clone(),
                        SourceMode::Files => {
                            if self.source_files.is_empty() {
                                String::new()
                            } else {
                                format!(
                                    "已選取 {} 個檔案 ({})",
                                    self.source_files.len(),
                                    self.source_files
                                        .iter()
                                        .filter_map(|p| p.file_name().and_then(|n| n.to_str()))
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                )
                            }
                        }
                    };
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("瀏覽...").clicked() {
                            self.pick_source();
                        }
                        let w = ui.available_width().max(80.0);
                        ui.add_enabled(
                            false,
                            egui::TextEdit::singleline(&mut display).desired_width(w),
                        );
                    });
                });
            });

            ui.add_space(6.0);

            // 2. 目標 group
            ui.group(|ui| {
                ui.set_width(ui.available_width());
                ui.strong("目標");
                ui.add_space(4.0);

                ui.horizontal_wrapped(|ui| {
                    for cat in [
                        Category::Presentation,
                        Category::Image,
                        Category::Pdf,
                        Category::Document,
                    ] {
                        if ui
                            .radio_value(&mut self.target_category, cat, cat.label())
                            .changed()
                        {
                            self.target_format = cat.default_target_format().to_string();
                        }
                    }
                });

                ui.horizontal_wrapped(|ui| {
                    ui.label("目標格式：");
                    ui.add_enabled_ui(!self.upgrade_mode, |ui| {
                        egui::ComboBox::from_id_salt("dst_fmt")
                            .selected_text(&self.target_format)
                            .show_ui(ui, |ui| {
                                for ext in self.target_category.extensions() {
                                    ui.selectable_value(
                                        &mut self.target_format,
                                        (*ext).to_string(),
                                        *ext,
                                    );
                                }
                            });
                    });
                    if self.upgrade_mode {
                        ui.small("（已啟用舊版升級模式，將依來源副檔名自動對應新版格式）");
                    }
                });

                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .checkbox(&mut self.upgrade_mode, "特殊功能：舊版檔案自動升級模式")
                        .changed()
                    {
                        self.save_settings();
                    }
                    ui.colored_label(
                        egui::Color32::from_gray(100),
                        "（僅自動將早期舊格式 .ppt/.pps/.odp→.pptx、.doc/.odt/.rtf→.docx；已是新版或圖片/PDF 檔案將自動略過）",
                    );
                });

                ui.horizontal(|ui| {
                    ui.label("輸出資料夾：");
                    let mut out_disp = self.output_dir.clone();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("瀏覽...").clicked() {
                            self.pick_output_dir();
                        }
                        let w = ui.available_width().max(80.0);
                        ui.add_enabled(
                            false,
                            egui::TextEdit::singleline(&mut out_disp).desired_width(w),
                        );
                    });
                });

                ui.horizontal(|ui| {
                    ui.label("自訂輸出檔名（選填）：");
                    let w = ui.available_width().max(100.0);
                    ui.add(egui::TextEdit::singleline(&mut self.custom_name).desired_width(w));
                });
                ui.colored_label(
                    egui::Color32::from_gray(100),
                    "（留空沿用原檔名；多檔自動加編號且不覆蓋既有檔案）",
                );
            });

            ui.add_space(6.0);

            // 3. Controls & Font bar
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !self.is_running,
                        egui::Button::new("開始").min_size(egui::vec2(72.0, 28.0)),
                    )
                    .clicked()
                {
                    self.start();
                }
                if ui
                    .add_enabled(
                        self.is_running,
                        egui::Button::new("停止").min_size(egui::vec2(72.0, 28.0)),
                    )
                    .clicked()
                {
                    self.stop_flag.store(true, Ordering::SeqCst);
                    self.status_text = "正在停止...".to_string();
                }

                ui.add_space(12.0);
                ui.label("字體大小：");
                if ui.button("- 縮小").clicked() {
                    self.font_size = (self.font_size - 1.0).max(10.0);
                    apply_font_size(ctx, self.font_size);
                    self.save_settings();
                }
                ui.label(format!("{} pt", self.font_size as i32));
                if ui.button("+ 放大").clicked() {
                    self.font_size = (self.font_size + 1.0).min(20.0);
                    apply_font_size(ctx, self.font_size);
                    self.save_settings();
                }
                if ui.button("預設").clicked() {
                    self.font_size = DEFAULT_FONT_SIZE;
                    apply_font_size(ctx, self.font_size);
                    self.save_settings();
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("設定").clicked() {
                        self.temp_workers = self.max_workers;
                        self.show_settings = true;
                    }
                    if ui.button("使用教學").clicked() {
                        self.show_guide = true;
                    }
                    let theme_lbl = if self.dark_mode {
                        "淺色模式"
                    } else {
                        "深色模式"
                    };
                    if ui.button(theme_lbl).clicked() {
                        self.dark_mode = !self.dark_mode;
                        apply_theme(ctx, self.dark_mode);
                        self.save_settings();
                    }
                });
            });

            ui.add_space(6.0);

            // 4. Progress bar
            draw_rainbow_progress(ui, self.progress, self.dark_mode);

            ui.add_space(6.0);

            // 5. Log area
            ui.group(|ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(150.0);
                ui.strong("轉檔紀錄");
                ui.separator();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .stick_to_bottom(self.scroll_to_bottom)
                    .show(ui, |ui| {
                        for line in &self.logs {
                            ui.label(line);
                        }
                    });
                self.scroll_to_bottom = false;
            });
                });
        });

        if self.show_guide {
            egui::Window::new("使用教學（操作導覽）")
                .collapsible(false)
                .resizable(false)
                .min_width(560.0)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.strong("只要 4 個步驟即可完成批次轉檔：");
                    ui.add_space(8.0);
                    ui.label("1. 【來源】選擇「資料夾模式」（自動掃描子資料夾）或「選取檔案模式」（手動複選），也可直接將檔案或資料夾拖曳進視窗內。");
                    ui.add_space(6.0);
                    ui.label("2. 【目標】選擇要轉出的類別與格式，並設定「輸出資料夾」。若留空「自訂輸出檔名」會保留原本檔名，且遇同名自動加編號不覆蓋。");
                    ui.add_space(6.0);
                    ui.label("3. 【開始轉檔】按下「開始」後即可在下方看到即時進度與轉檔紀錄；若需調整並行速度，可點右側「設定」調整核心數。");
                    ui.add_space(6.0);
                    ui.label("4. 【特殊功能】若要將早期舊檔（如 .ppt / .doc）批次升為新版（.pptx / .docx），可勾選「舊版檔案自動升級模式」。");
                    ui.add_space(8.0);
                    ui.separator();
                    ui.small("畫質與引擎說明：圖片互轉與圖片轉 PDF 皆採 1:1 無損或最高畫質（JPG 100）；簡報 / 文件 / PDF 轉換需本機已安裝 LibreOffice 或 Microsoft Office。");
                    ui.add_space(10.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("我知道了").clicked() {
                            self.show_guide = false;
                        }
                    });
                });
        }

        if self.show_settings {
            let max_c = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4);
            egui::Window::new("效能設定")
                .collapsible(false)
                .resizable(false)
                .min_width(440.0)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("選擇運作模式或手動調整核心數：");
                    ui.add_space(8.0);
                    ui.columns(4, |cols| {
                        let p25 = ((max_c as f64) * 0.25).floor().max(1.0) as usize;
                        let p50 = ((max_c as f64) * 0.50).floor().max(1.0) as usize;
                        let p75 = ((max_c as f64) * 0.75).floor().max(1.0) as usize;
                        if cols[0]
                            .add_sized([cols[0].available_width(), 32.0], egui::Button::new("安靜 (25%)"))
                            .clicked()
                        {
                            self.temp_workers = p25;
                        }
                        if cols[1]
                            .add_sized([cols[1].available_width(), 32.0], egui::Button::new("平衡 (50%)"))
                            .clicked()
                        {
                            self.temp_workers = p50;
                        }
                        if cols[2]
                            .add_sized([cols[2].available_width(), 32.0], egui::Button::new("效能 (75%)"))
                            .clicked()
                        {
                            self.temp_workers = p75;
                        }
                        if cols[3]
                            .add_sized([cols[3].available_width(), 32.0], egui::Button::new("滿速 (100%)"))
                            .clicked()
                        {
                            self.temp_workers = max_c;
                        }
                    });
                    ui.add_space(12.0);
                    ui.scope(|ui| {
                        let slider_w = (ui.available_width() - 95.0).max(200.0);
                        ui.style_mut().spacing.slider_width = slider_w;
                        ui.add(egui::Slider::new(&mut self.temp_workers, 1..=max_c).text("核心"));
                    });
                    ui.add_space(6.0);
                    ui.vertical_centered(|ui| {
                        ui.strong(format!("目前設定：{} 核心", self.temp_workers));
                    });
                    ui.add_space(12.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("取消").clicked() {
                            self.show_settings = false;
                        }
                        if ui.button("儲存設定").clicked() {
                            self.max_workers = self.temp_workers;
                            self.save_settings();
                            self.show_settings = false;
                        }
                    });
                });
        }
    }
}

fn apply_theme(ctx: &egui::Context, dark: bool) {
    if dark {
        ctx.options_mut(|o| o.theme_preference = egui::ThemePreference::Dark);
        ctx.set_theme(egui::Theme::Dark);
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = egui::Color32::from_rgb(30, 32, 36);
        visuals.window_fill = egui::Color32::from_rgb(36, 39, 44);
        visuals.widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(52, 56, 64);
        visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(52, 56, 64);
        visuals.widgets.inactive.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(90, 96, 108));
        visuals.widgets.inactive.fg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(235, 238, 242));
        visuals.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(66, 80, 102);
        visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(66, 80, 102);
        visuals.widgets.hovered.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(110, 160, 230));
        visuals.widgets.hovered.fg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::WHITE);
        visuals.widgets.active.weak_bg_fill = egui::Color32::from_rgb(76, 98, 130);
        visuals.widgets.active.bg_fill = egui::Color32::from_rgb(76, 98, 130);
        ctx.set_visuals_of(egui::Theme::Dark, visuals.clone());
        ctx.set_visuals(visuals);
    } else {
        ctx.options_mut(|o| o.theme_preference = egui::ThemePreference::Light);
        ctx.set_theme(egui::Theme::Light);
        let mut visuals = egui::Visuals::light();
        visuals.widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(240, 242, 245);
        visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(240, 242, 245);
        visuals.widgets.inactive.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(160, 170, 180));
        visuals.widgets.inactive.fg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(20, 20, 20));
        visuals.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(220, 232, 248);
        visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(220, 232, 248);
        visuals.widgets.hovered.bg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(80, 130, 200));
        visuals.widgets.hovered.fg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(10, 10, 10));
        visuals.widgets.active.weak_bg_fill = egui::Color32::from_rgb(195, 215, 240);
        visuals.widgets.active.bg_fill = egui::Color32::from_rgb(195, 215, 240);
        visuals.widgets.active.fg_stroke =
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(10, 10, 10));
        ctx.set_visuals_of(egui::Theme::Light, visuals.clone());
        ctx.set_visuals(visuals);
    }
}

fn draw_rainbow_progress(ui: &mut egui::Ui, progress: f32, dark_mode: bool) {
    let p = progress.clamp(0.0, 1.0);
    let desired_size = egui::vec2(ui.available_width(), 24.0);
    let (rect, _) = ui.allocate_exact_size(desired_size, egui::Sense::hover());

    let track_fill = if dark_mode {
        egui::Color32::from_rgb(44, 48, 54)
    } else {
        egui::Color32::from_rgb(230, 233, 238)
    };
    let border_col = if dark_mode {
        egui::Color32::from_rgb(90, 96, 108)
    } else {
        egui::Color32::from_rgb(170, 178, 188)
    };

    ui.painter().rect(
        rect,
        egui::Rounding::same(6.0),
        track_fill,
        egui::Stroke::new(1.0_f32, border_col),
    );

    if p > 0.002 {
        let fill_w = (rect.width() - 2.0) * p;
        let fill_rect = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 1.0, rect.top() + 1.0),
            egui::vec2(fill_w.max(2.0), rect.height() - 2.0),
        );
        let mut mesh = egui::Mesh::default();
        let segments = 24usize;
        for i in 0..=segments {
            let t_local = (i as f32) / (segments as f32);
            let x = egui::lerp(fill_rect.left()..=fill_rect.right(), t_local);
            let hue = (t_local * p) * 0.82;
            let col = egui::ecolor::Hsva::new(hue, 0.82, 0.92, 1.0).into();
            mesh.colored_vertex(egui::pos2(x, fill_rect.top()), col);
            mesh.colored_vertex(egui::pos2(x, fill_rect.bottom()), col);
            if i > 0 {
                let base = ((i - 1) * 2) as u32;
                mesh.add_triangle(base, base + 1, base + 2);
                mesh.add_triangle(base + 1, base + 3, base + 2);
            }
        }
        ui.painter().add(egui::Shape::mesh(mesh));
    }

    let pct_text = format!("{:.0}%", p * 100.0);
    let text_col = if dark_mode {
        egui::Color32::WHITE
    } else {
        egui::Color32::from_rgb(20, 20, 20)
    };
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        pct_text,
        egui::TextStyle::Body.resolve(ui.style()),
        text_col,
    );
}

fn apply_font_size(ctx: &egui::Context, base_size: f32) {
    let mut style = (*ctx.style()).clone();
    style
        .text_styles
        .insert(egui::TextStyle::Body, egui::FontId::proportional(base_size));
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::proportional(base_size),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::proportional((base_size * 0.85).max(9.0)),
    );
    ctx.set_style(style);
}

fn setup_cjk_fonts(ctx: &egui::Context) {
    let candidates: &[&str] = &[
        r"C:\Windows\Fonts\msjh.ttc",
        r"C:\Windows\Fonts\msjhbd.ttc",
        r"C:\Windows\Fonts\mingliu.ttc",
        r"C:\Windows\Fonts\simsun.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
    ];

    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let mut fonts = egui::FontDefinitions::default();
            fonts.font_data.insert(
                "cjk_font".to_owned(),
                egui::FontData::from_owned(bytes).into(),
            );
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "cjk_font".to_owned());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("cjk_font".to_owned());
            ctx.set_fonts(fonts);
            return;
        }
    }
}
