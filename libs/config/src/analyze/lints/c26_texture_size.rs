use std::{ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, ProjectConfig, RuntimeArguments};
use hemtt_workspace::{
    WorkspacePath,
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{analyze::LintData, Item, Property, Str, Value};

crate::analyze::lint!(LintC26TextureSize);

impl Lint<LintData> for LintC26TextureSize {
    fn ident(&self) -> &'static str {
        "texture_size"
    }

    fn sort(&self) -> u32 {
        260
    }

    fn description(&self) -> &'static str {
        "Reports on textures used on models with a size that is not a power of two"
    }

    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```hpp
class abe_box {
    hiddenSelectionsTextures[] = {"z\abe\addons\main\data\box_co.paa"}; // 1000x1000
};
```

**Correct**
```hpp
class abe_box {
    hiddenSelectionsTextures[] = {"z\abe\addons\main\data\box_co.paa"}; // 1024x1024
};
```

### Explanation

The width and height of a texture used on a model have to be a power of two, such as 512, 1024 or 2048. They do not have to be the same. Other sizes can't have all of the smaller versions that are used at a distance.

The textures in `hiddenSelectionsTextures[]` and in materials are checked, when they are part of the project. Textures for the UI can have any size, and are not checked.
"#
    }

    fn default_config(&self) -> LintConfig {
        LintConfig::warning()
    }

    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![Box::new(Runner)]
    }
}

struct Runner;
impl LintRunner<LintData> for Runner {
    type Target = Property;
    fn run(
        &self,
        project: Option<&ProjectConfig>,
        config: &LintConfig,
        processed: Option<&Processed>,
        _runtime: &RuntimeArguments,
        target: &Property,
        _data: &LintData,
    ) -> Codes {
        let (Some(project), Some(processed)) = (project, processed) else {
            return Vec::new();
        };
        let Property::Entry { name, value, .. } = target else {
            return Vec::new();
        };
        let name = name.as_str();
        let textures: Vec<&Str> = match value {
            Value::Array(array) if name.eq_ignore_ascii_case("hiddenSelectionsTextures") => array
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Str(texture) => Some(texture),
                    _ => None,
                })
                .collect(),
            Value::Str(texture) if name.eq_ignore_ascii_case("texture") => {
                let in_material = processed
                    .sources()
                    .first()
                    .is_some_and(|(path, _)| is_material(path));
                if !in_material {
                    return Vec::new();
                }
                vec![texture]
            }
            _ => return Vec::new(),
        };
        textures
            .into_iter()
            .filter_map(|texture| {
                let (width, height) = size(texture.value(), project, processed)?;
                if width.is_power_of_two() && height.is_power_of_two() {
                    return None;
                }
                Some(Arc::new(CodeC26TextureSize::new(
                    texture.span().start + 1..texture.span().end - 1,
                    processed,
                    (width, height),
                    config.severity(),
                )) as Arc<dyn Code>)
            })
            .collect()
    }
}

fn is_material(path: &WorkspacePath) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("rvmat"))
}

/// The size of a texture in the project
fn size(texture: &str, project: &ProjectConfig, processed: &Processed) -> Option<(u16, u16)> {
    let lower = texture.to_ascii_lowercase();
    if lower.rsplit_once('.').is_none_or(|(_, extension)| extension != "paa")
        || !project
            .expected_paths()
            .iter()
            .any(|path| lower.starts_with(path))
    {
        return None;
    }
    let (source, _) = processed.sources().first()?;
    let path = source
        .locate(&format!("\\{}", texture.trim_start_matches('\\')))
        .ok()??
        .path;
    hemtt_paa::Paa::read_size(path.open_file().ok()?).ok()
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeC26TextureSize {
    span: Range<usize>,
    size: (u16, u16),
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeC26TextureSize {
    fn ident(&self) -> &'static str {
        "L-C26"
    }

    fn link(&self) -> Option<&str> {
        Some("/lints/config.html#texture_size")
    }

    fn severity(&self) -> Severity {
        self.severity
    }

    fn message(&self) -> String {
        "size of the texture is not a power of two".to_string()
    }

    fn label_message(&self) -> String {
        format!("{}x{}", self.size.0, self.size.1)
    }

    fn help(&self) -> Option<String> {
        Some(format!(
            "resize it to {}x{}",
            nearest(self.size.0),
            nearest(self.size.1)
        ))
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

/// The closest power of two
fn nearest(size: u16) -> u32 {
    let size = u32::from(size).max(1);
    let above = size.next_power_of_two();
    let below = if above == size { size } else { above / 2 };
    if size - below < above - size {
        below
    } else {
        above
    }
}

impl CodeC26TextureSize {
    #[must_use]
    pub fn new(
        span: Range<usize>,
        processed: &Processed,
        size: (u16, u16),
        severity: Severity,
    ) -> Self {
        Self {
            span,
            size,
            severity,
            diagnostic: None,
        }
        .generate_processed(processed)
    }

    fn generate_processed(mut self, processed: &Processed) -> Self {
        self.diagnostic = Diagnostic::from_code_processed(&self, self.span.clone(), processed);
        self
    }
}
