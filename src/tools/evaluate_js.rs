use super::Tool;
use crate::runtime::{Engine, Script};
use anyhow::Result;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use std::{cell::RefCell, path::PathBuf, rc::Rc};

#[derive(Deserialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
#[schemars(extend("type" = "object"))]
pub enum EvaluateParameters {
    File {
        /// JavaScript file to run in the current renderer, relative to the workspace or absolute.
        path: PathBuf,
    },
    Inline {
        /// Small inline inspection or live adjustment. Use return to produce a result.
        code: String,
    },
}
pub struct EvaluateJs {
    pub engine: Rc<RefCell<Engine>>,
}
impl Tool<EvaluateParameters> for EvaluateJs {
    const NAME: &'static str = "evaluate_js";
    const DESCRIPTION: &'static str = "Run a JavaScript file in the current renderer using path, or use code for small inline inspections. Supply exactly one of path or code. Use return for results. This preserves the current renderer and its state.";
    type Output = Value;
    fn execute(&mut self, params: EvaluateParameters) -> Result<Value> {
        let script = match params {
            EvaluateParameters::File { path } => Script::read(path)?,
            EvaluateParameters::Inline { code } => Script {
                path: "<evaluate_js>".into(),
                code,
            },
        };
        self.engine.borrow().run_script(&script, 5000)
    }
}
