use super::Tool;
use anyhow::Result;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use std::{cell::RefCell, rc::Rc};

pub type EventBuffer = Rc<RefCell<Vec<Value>>>;
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventsParameters {}
pub struct ReadEvents {
    pub events: EventBuffer,
}
impl Tool<EventsParameters> for ReadEvents {
    const NAME: &'static str = "read_events";
    const DESCRIPTION:&'static str="Read and drain recent raw local input events. These events do not automatically wake the agent.";
    type Output = Vec<Value>;
    fn execute(&mut self, _: EventsParameters) -> Result<Vec<Value>> {
        Ok(std::mem::take(&mut *self.events.borrow_mut()))
    }
}
