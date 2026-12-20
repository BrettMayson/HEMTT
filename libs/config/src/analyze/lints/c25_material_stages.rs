use std::{ops::Range, sync::Arc};

use hemtt_common::config::{LintConfig, ProjectConfig, RuntimeArguments};
use hemtt_workspace::{
    lint::{AnyLintRunner, Lint, LintRunner},
    reporting::{Code, Codes, Diagnostic, Processed, Severity},
};

use crate::{analyze::LintData, Class, Config, Property, Str, Value};

crate::analyze::lint!(LintC25MaterialStages);

impl Lint<LintData> for LintC25MaterialStages {
    fn ident(&self) -> &'static str {
        "material_stages"
    }

    fn sort(&self) -> u32 {
        250
    }

    fn description(&self) -> &'static str {
        "Reports on textures in a stage of a material that is for another kind of texture"
    }

    fn documentation(&self) -> &'static str {
        r#"### Example

**Incorrect**
```cpp
PixelShaderID = "Super";
VertexShaderID = "Super";
class Stage1 {
    texture = "z\abe\addons\main\data\box_smdi.paa"; // Stage1 is for the normal map
};
class Stage5 {
    texture = "z\abe\addons\main\data\box_nohq.paa"; // Stage5 is for the specular map
};
```

**Correct**
```cpp
PixelShaderID = "Super";
VertexShaderID = "Super";
class Stage1 {
    texture = "z\abe\addons\main\data\box_nohq.paa";
};
class Stage5 {
    texture = "z\abe\addons\main\data\box_smdi.paa";
};
```

### Explanation

Each stage of a shader uses its texture for something else. The suffix of a texture tells what it contains, and how its channels are stored. The game does not report a texture that is in the wrong stage, the material just looks wrong.

Only normal maps (`_nohq`), specular maps (`_smdi`) and ambient shadow maps (`_as`) are checked, as these are stored in a way that no other stage can use. Only the `Super` shader and the shaders starting with `NormalMap` are checked.
"#
    }

    fn default_config(&self) -> LintConfig {
        LintConfig::warning()
    }

    fn runners(&self) -> Vec<Box<dyn AnyLintRunner<LintData>>> {
        vec![Box::new(Runner)]
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Normal,
    Specular,
    Shadow,
    /// Colors, details and masks, they can stand in for each other
    Other,
}

impl Kind {
    /// What a texture contains, `None` if it isn't known from its name
    fn of_texture(path: &str) -> Option<Self> {
        if path.starts_with('#') {
            return None;
        }
        let path = path.to_ascii_lowercase();
        let name = path.rsplit(['\\', '/']).next()?;
        let stem = name.split_once('.').map_or(name, |(stem, _)| stem);
        match stem.rsplit_once('_')?.1 {
            "no" | "nohq" | "nof" | "nofhq" | "nofex" | "non" | "nopx" | "novhq" | "ns"
            | "nshq" | "nsex" => Some(Self::Normal),
            "sm" | "smdi" => Some(Self::Specular),
            "as" | "ads" | "adshq" => Some(Self::Shadow),
            "co" | "ca" | "cdt" | "dt" | "mc" | "mca" | "mco" | "mask" | "lco" | "lca" => {
                Some(Self::Other)
            }
            _ => None,
        }
    }

    /// What a stage of a shader is for, `None` if it isn't known
    fn of_stage(shader: &str, stage: &str) -> Option<Self> {
        let stages: &[Self] = match shader.to_ascii_lowercase().as_str() {
            "super" => &[
                Self::Normal,
                Self::Other,
                Self::Other,
                Self::Shadow,
                Self::Specular,
            ],
            "normalmap" => &[Self::Normal],
            "normalmapspecularmap" | "normalmapspeculardimap" => &[Self::Normal, Self::Specular],
            "normalmapdetailspecularmap" | "normalmapdetailspeculardimap" => {
                &[Self::Normal, Self::Other, Self::Specular]
            }
            _ => return None,
        };
        let number: usize = stage
            .to_ascii_lowercase()
            .strip_prefix("stage")?
            .parse()
            .ok()?;
        stages.get(number.checked_sub(1)?).copied()
    }

    const fn describe(self) -> &'static str {
        match self {
            Self::Normal => "a normal map, like `_nohq`",
            Self::Specular => "a specular map, like `_smdi`",
            Self::Shadow => "an ambient shadow map, like `_as`",
            Self::Other => "a color, detail or macro texture",
        }
    }
}

struct Runner;
impl LintRunner<LintData> for Runner {
    type Target = Config;
    fn run(
        &self,
        _project: Option<&ProjectConfig>,
        config: &LintConfig,
        processed: Option<&Processed>,
        _runtime: &RuntimeArguments,
        target: &Config,
        _data: &LintData,
    ) -> Codes {
        let Some(processed) = processed else {
            return Vec::new();
        };
        let Some(shader) = string(&target.0, "PixelShaderID") else {
            return Vec::new();
        };
        let mut codes: Codes = Vec::new();
        for property in &target.0 {
            let Property::Class(Class::Local { name: stage, properties, .. }) = property else {
                continue;
            };
            let Some(texture) = string(properties, "texture") else {
                continue;
            };
            let Some(expected) = Kind::of_stage(shader.value(), stage.as_str()) else {
                continue;
            };
            let Some(found) = Kind::of_texture(texture.value()) else {
                continue;
            };
            if found != expected {
                codes.push(Arc::new(CodeC25MaterialStages::new(
                    texture.span().start + 1..texture.span().end - 1,
                    processed,
                    stage.as_str().to_string(),
                    shader.value().to_string(),
                    expected,
                    config.severity(),
                )));
            }
        }
        codes
    }
}

fn string<'a>(properties: &'a [Property], key: &str) -> Option<&'a Str> {
    properties.iter().find_map(|property| match property {
        Property::Entry { name, value: Value::Str(value), .. }
            if name.as_str().eq_ignore_ascii_case(key) =>
        {
            Some(value)
        }
        _ => None,
    })
}

#[allow(clippy::module_name_repetitions)]
pub struct CodeC25MaterialStages {
    span: Range<usize>,
    stage: String,
    shader: String,
    expected: Kind,
    severity: Severity,
    diagnostic: Option<Diagnostic>,
}

impl Code for CodeC25MaterialStages {
    fn ident(&self) -> &'static str {
        "L-C25"
    }

    fn link(&self) -> Option<&str> {
        Some("/lints/config.html#material_stages")
    }

    fn severity(&self) -> Severity {
        self.severity
    }

    fn message(&self) -> String {
        format!("texture can't be used in `{}`", self.stage)
    }

    fn label_message(&self) -> String {
        "wrong kind of texture".to_string()
    }

    fn note(&self) -> Option<String> {
        Some(format!(
            "`{}` of `{}` is for {}",
            self.stage,
            self.shader,
            self.expected.describe()
        ))
    }

    fn diagnostic(&self) -> Option<Diagnostic> {
        self.diagnostic.clone()
    }
}

impl CodeC25MaterialStages {
    #[must_use]
    fn new(
        span: Range<usize>,
        processed: &Processed,
        stage: String,
        shader: String,
        expected: Kind,
        severity: Severity,
    ) -> Self {
        Self {
            span,
            stage,
            shader,
            expected,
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
