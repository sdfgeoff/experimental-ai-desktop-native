use super::Tool;
use crate::{
    gpu::Gpu,
    runtime::{Engine, Notice, Output, Script},
};
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, path::PathBuf, rc::Rc};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InstallParameters {
    /// Absolute script filename, or a path relative to the workspace.
    pub path: PathBuf,
}
#[derive(Serialize)]
pub struct Installed {
    installed: bool,
    path: String,
    width: u32,
    height: u32,
}
pub struct InstallRenderer {
    pub engine: Rc<RefCell<Engine>>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub session: PathBuf,
    pub output: Output,
}
impl Tool<InstallParameters> for InstallRenderer {
    const NAME: &'static str = "install_renderer";
    const DESCRIPTION: &'static str = "Load a renderer from a JavaScript file on disk into a fresh runtime. Edit the file with normal tools, then explicitly install it. Failed setup/first frame preserves the current renderer. Check read_console afterward.";
    type Output = Installed;
    fn execute(&mut self, params: InstallParameters) -> Result<Installed> {
        let script = Script::read(params.path)?;
        let (width, height) = {
            let engine = self.engine.borrow();
            let gpu = engine.gpu.borrow();
            (gpu.target.width, gpu.target.height)
        };
        let candidate = Engine::from_script(
            Gpu::new(self.device.clone(), self.queue.clone(), width, height),
            &script,
            self.output.clone(),
        )?;
        script.save(&self.session)?;
        *self.engine.borrow_mut() = candidate;
        self.output.send(Notice::Target(
            self.engine.borrow().gpu.borrow().target.clone(),
        ));
        Ok(Installed {
            installed: true,
            path: script.path,
            width,
            height,
        })
    }
}
