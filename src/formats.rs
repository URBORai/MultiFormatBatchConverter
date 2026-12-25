#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Presentation,
    Image,
    Pdf,
    Document,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Self::Presentation => "簡報",
            Self::Image => "圖片",
            Self::Pdf => "PDF",
            Self::Document => "文件",
        }
    }

    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Presentation => &["pptx", "ppt", "odp", "ppsx"],
            Self::Image => &["png", "jpg", "jpeg", "webp", "bmp", "tiff", "gif", "ico"],
            Self::Pdf => &["pdf"],
            Self::Document => &["docx", "doc", "odt", "rtf", "txt"],
        }
    }

    pub fn default_target_format(self) -> &'static str {
        self.extensions()[0]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceMode {
    Folder,
    Files,
}

/// Returns the upgraded modern extension if `ext` is a legacy format.
pub fn upgrade_target_ext(ext: &str) -> Option<&'static str> {
    match ext.to_ascii_lowercase().as_str() {
        "ppt" | "pps" | "odp" => Some("pptx"),
        "doc" | "odt" | "rtf" => Some("docx"),
        _ => None,
    }
}
