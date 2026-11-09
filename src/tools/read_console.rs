use super::Tool;
use crate::console::{Console, ConsolePage};
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
use std::sync::{Arc, Mutex};

#[derive(JsonSchema, Serialize)]
#[schemars(extend("minimum" = PageSize::MIN, "maximum" = PageSize::MAX))]
pub struct PageSize(u16);
impl PageSize {
    const MIN: u16 = 1;
    const MAX: u16 = 256;
    pub fn get(&self) -> usize {
        self.0 as usize
    }
}
impl Default for PageSize {
    fn default() -> Self {
        Self(100)
    }
}
impl<'de> Deserialize<'de> for PageSize {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let value = u16::deserialize(deserializer)?;
        if !(Self::MIN..=Self::MAX).contains(&value) {
            return Err(serde::de::Error::custom("limit must be between 1 and 256"));
        }
        Ok(Self(value))
    }
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConsoleParameters {
    /// Read entries after this ID without draining history. Defaults to zero.
    #[serde(default)]
    pub after_id: u64,
    /// Maximum entries returned (1 to 256). Defaults to 100.
    #[serde(default)]
    pub limit: PageSize,
}
pub struct ReadConsole {
    pub console: Arc<Mutex<Console>>,
}
impl Tool<ConsoleParameters> for ReadConsole {
    const NAME: &'static str = "read_console";
    const DESCRIPTION:&'static str="Read virtual console logs and script/GPU errors without draining history. After installing or changing code, check this console and fix new errors before finishing. Follow next_id with after_id to read through latest_id.";
    type Output = ConsolePage;
    fn execute(&mut self, params: ConsoleParameters) -> Result<ConsolePage> {
        Ok(self
            .console
            .lock()
            .unwrap()
            .page(params.after_id, params.limit.get()))
    }
}
