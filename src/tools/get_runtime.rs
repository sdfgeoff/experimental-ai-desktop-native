use super::{EventBuffer, Tool};
use crate::runtime::Engine;
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{cell::RefCell, rc::Rc};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuntimeParameters {}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeInfo {
    width: u32,
    height: u32,
    running: bool,
    events_running: bool,
    state: Value,
    source: String,
    source_path: String,
    events: Vec<Value>,
    api_source: &'static str,
    backend: &'static str,
}
pub struct GetRuntime {
    pub engine: Rc<RefCell<Engine>>,
    pub events: EventBuffer,
}
impl Tool<RuntimeParameters> for GetRuntime {
    const NAME: &'static str = "get_runtime";
    const DESCRIPTION: &'static str =
        "Inspect native runtime status, installed source and recent input events.";
    type Output = RuntimeInfo;
    fn execute(&mut self, _: RuntimeParameters) -> Result<RuntimeInfo> {
        let engine = self.engine.borrow();
        let (width, height) = {
            let gpu = engine.gpu.borrow();
            (gpu.target.width, gpu.target.height)
        };
        Ok(RuntimeInfo {
            width,
            height,
            running: engine.running,
            events_running: engine.events_running,
            state: engine.eval("api.state", 500).unwrap_or(Value::Null),
            source: engine.source.clone(),
            source_path: engine.source_path.clone(),
            events: self.events.borrow().clone(),
            api_source: ".local/field/api.js",
            backend:
                "native QuickJS + wgpu; no DOM, Canvas2D, WebGL, screenshots sent automatically",
        })
    }
}
