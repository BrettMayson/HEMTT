// From https://github.com/acemod/arma3-wiki/pull/3893
use arma3_wiki::model::{Param, Value};

#[derive(Debug, Clone, Default)]
pub struct Function {
    /// Function name, if known
    name: Option<String>,
    /// Return type, if known
    ret: Option<Value>,
    params: Vec<Param>,
    example: String,
}
impl Function {
    #[must_use]
    pub const fn new(
        name: Option<String>,
        ret: Option<Value>,
        params: Vec<Param>,
        example: String,
    ) -> Self {
        Self {
            name,
            ret,
            params,
            example,
        }
    }
    #[must_use]
    pub const fn name(&self) -> Option<&String> {
        self.name.as_ref()
    }
    #[must_use]
    pub const fn ret(&self) -> Option<&Value> {
        self.ret.as_ref()
    }
    #[must_use]
    pub fn params(&self) -> &[Param] {
        &self.params
    }
    #[must_use]
    pub fn param_get(&self, index: usize) -> Option<&Param> {
        self.params.get(index)
    }
    #[must_use]
    pub fn example(&self) -> &str {
        &self.example
    }
}
