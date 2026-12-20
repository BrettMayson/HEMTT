use std::sync::Arc;

use hemtt_workspace::reporting::{Code, Diagnostic, Severity};

pub struct TextureSize {
    p3d: String,
    textures: Vec<(String, (u16, u16))>,
}

impl Code for TextureSize {
    fn ident(&self) -> &'static str {
        "BBE12"
    }

    fn severity(&self) -> Severity {
        Severity::Warning
    }

    fn message(&self) -> String {
        format!(
            "{} uses {} texture{} with a size that is not a power of two:\n  {}",
            self.p3d,
            self.textures.len(),
            if self.textures.len() == 1 { "" } else { "s" },
            self.textures
                .iter()
                .map(|(texture, (width, height))| format!("{texture} ({width}x{height})"))
                .collect::<Vec<_>>()
                .join("\n  ")
        )
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        Some(Diagnostic::from_code(self))
    }
}

impl TextureSize {
    pub fn code(p3d: String, textures: Vec<(String, (u16, u16))>) -> Arc<dyn Code> {
        Arc::new(Self { p3d, textures })
    }
}
