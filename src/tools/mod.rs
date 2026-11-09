//! Typed tools own their capabilities. Only adapters at the transport boundary handle JSON.
mod evaluate_js;
mod get_runtime;
mod install_renderer;
mod read_console;
mod read_events;

use anyhow::{bail, Context, Result};
use schemars::{generate::SchemaSettings, JsonSchema, Schema};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::marker::PhantomData;

pub use evaluate_js::{EvaluateJs, EvaluateParameters};
pub use get_runtime::{GetRuntime, RuntimeParameters};
pub use install_renderer::{InstallParameters, InstallRenderer};
pub use read_console::{ConsoleParameters, ReadConsole};
pub use read_events::{EventBuffer, EventsParameters, ReadEvents};

pub trait Tool<I: DeserializeOwned + JsonSchema> {
    const NAME: &'static str;
    const DESCRIPTION: &'static str;
    type Output: Serialize;
    fn execute(&mut self, params: I) -> Result<Self::Output>;
}

#[derive(Clone, Serialize)]
pub struct Definition {
    pub name: &'static str,
    pub description: &'static str,
    #[serde(rename = "inputSchema")]
    pub input_schema: Schema,
}
fn definition<T: Tool<I>, I: DeserializeOwned + JsonSchema>() -> Definition {
    let mut settings = SchemaSettings::draft07();
    settings.inline_subschemas = true;
    settings.meta_schema = None;
    // Match the type consumed by Deserialize, including defaults and denied unknown fields.
    settings.contract = schemars::generate::Contract::Deserialize;
    Definition {
        name: T::NAME,
        description: T::DESCRIPTION,
        input_schema: settings.into_generator().into_root_schema_for::<I>(),
    }
}

trait ErasedTool {
    fn name(&self) -> &'static str;
    fn execute(&mut self, params: Value) -> Result<Value>;
}
struct Adapter<T, I> {
    tool: T,
    input: PhantomData<fn(I)>,
}
impl<T: Tool<I>, I: DeserializeOwned + JsonSchema> ErasedTool for Adapter<T, I> {
    fn name(&self) -> &'static str {
        T::NAME
    }
    fn execute(&mut self, params: Value) -> Result<Value> {
        let params = serde_json::from_value::<I>(params)
            .with_context(|| format!("Invalid arguments for {}", T::NAME))?;
        serde_json::to_value(self.tool.execute(params)?).context("Cannot serialize tool result")
    }
}
#[derive(Default)]
pub struct Registry {
    tools: Vec<Box<dyn ErasedTool>>,
}
impl Registry {
    fn register<T: Tool<I> + 'static, I: DeserializeOwned + JsonSchema + 'static>(
        &mut self,
        tool: T,
    ) {
        assert!(
            !self.tools.iter().any(|t| t.name() == T::NAME),
            "Duplicate tool name: {}",
            T::NAME
        );
        self.tools.push(Box::new(Adapter::<T, I> {
            tool,
            input: PhantomData,
        }));
    }
    pub fn execute(&mut self, name: &str, params: Value) -> Result<Value> {
        match self.tools.iter_mut().find(|t| t.name() == name) {
            Some(tool) => tool.execute(params),
            None => bail!("Unknown tool: {name}"),
        }
    }
}

// A single list couples model definitions, allowed names, and executable adapters.
// This struct is the registry's constructor, never an execution context passed to tools.
macro_rules! tool_set {
    ($($field:ident: $tool:ty => $input:ty),+ $(,)?)=>{
        pub struct ToolSet { $(pub $field: $tool),+ }
        impl ToolSet {
            pub fn definitions()->Vec<Definition> {vec![$(definition::<$tool,$input>()),+]}
            pub fn contains(name:&str)->bool {[$(<$tool as Tool<$input>>::NAME),+].contains(&name)}
            pub fn into_registry(self)->Registry {
                let mut registry=Registry::default();
                $(registry.register::<$tool,$input>(self.$field);)+
                registry
            }
        }
    }
}
tool_set! {
    install: InstallRenderer => InstallParameters,
    evaluate: EvaluateJs => EvaluateParameters,
    inspect: GetRuntime => RuntimeParameters,
    console: ReadConsole => ConsoleParameters,
    events: ReadEvents => EventsParameters,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use serde_json::json;
    use std::{cell::Cell, collections::HashSet, rc::Rc};

    fn contract<I: DeserializeOwned + JsonSchema>(
        name: &str,
        valid: Vec<Value>,
        invalid: Vec<Value>,
    ) {
        let definition = ToolSet::definitions()
            .into_iter()
            .find(|d| d.name == name)
            .unwrap();
        let schema = serde_json::to_value(definition.input_schema).unwrap();
        let validator = jsonschema::validator_for(&schema).unwrap();
        for value in valid {
            assert!(
                validator.is_valid(&value),
                "{name} schema rejected {value}: {schema}"
            );
            assert!(
                serde_json::from_value::<I>(value.clone()).is_ok(),
                "{name} deserializer rejected {value}"
            );
        }
        for value in invalid {
            assert!(
                !validator.is_valid(&value),
                "{name} schema accepted {value}: {schema}"
            );
            assert!(
                serde_json::from_value::<I>(value.clone()).is_err(),
                "{name} deserializer accepted {value}"
            );
        }
    }
    #[test]
    fn schemas_match_deserialization_for_every_registered_tool() {
        contract::<InstallParameters>(
            "install_renderer",
            vec![json!({"path":"renderers/desktop.js"})],
            vec![
                json!({}),
                json!({"path":null}),
                json!({"path":12}),
                json!({"path":"a","code":"b"}),
                json!({"code":"a"}),
            ],
        );
        contract::<EvaluateParameters>(
            "evaluate_js",
            vec![
                json!({"path":"scripts/update.js"}),
                json!({"code":"return 42"}),
            ],
            vec![
                json!({}),
                json!({"path":"a","code":"b"}),
                json!({"path":null}),
                json!({"code":12}),
                json!({"code":"return 1","extra":1}),
            ],
        );
        contract::<ConsoleParameters>(
            "read_console",
            vec![
                json!({}),
                json!({"after_id":0,"limit":1}),
                json!({"after_id":30,"limit":256}),
            ],
            vec![
                json!({"limit":0}),
                json!({"limit":257}),
                json!({"limit":-1}),
                json!({"after_id":-1}),
                json!({"limit":null}),
                json!({"unexpected":true}),
            ],
        );
        contract::<RuntimeParameters>(
            "get_runtime",
            vec![json!({})],
            vec![Value::Null, json!({"unknown":1})],
        );
        contract::<EventsParameters>(
            "read_events",
            vec![json!({})],
            vec![Value::Null, json!({"unknown":1})],
        );
        let definitions = ToolSet::definitions();
        let mut names = HashSet::new();
        for definition in definitions {
            assert!(names.insert(definition.name), "Duplicate name");
            assert!(ToolSet::contains(definition.name));
            assert!(!definition.description.is_empty());
        }
        for private in ["event", "capture_screen", "resume", "shutdown", "unknown"] {
            assert!(!ToolSet::contains(private));
        }
    }

    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Add {
        amount: u32,
    }
    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Read {}
    #[derive(Clone)]
    struct Counter {
        value: Rc<Cell<u32>>,
    }
    impl Tool<Add> for Counter {
        const NAME: &'static str = "add";
        const DESCRIPTION: &'static str = "Add to the shared counter";
        type Output = u32;
        fn execute(&mut self, params: Add) -> Result<u32> {
            self.value.set(self.value.get() + params.amount);
            Ok(self.value.get())
        }
    }
    impl Tool<Read> for Counter {
        const NAME: &'static str = "read";
        const DESCRIPTION: &'static str = "Read the shared counter";
        type Output = u32;
        fn execute(&mut self, _: Read) -> Result<u32> {
            Ok(self.value.get())
        }
    }
    #[test]
    fn erased_dispatch_supports_multiple_inputs_for_shared_context_and_repeated_calls() {
        let counter = Counter {
            value: Rc::new(Cell::new(0)),
        };
        let mut registry = Registry::default();
        registry.register::<Counter, Add>(counter.clone());
        registry.register::<Counter, Read>(counter);
        assert_eq!(registry.execute("add", json!({"amount":2})).unwrap(), 2);
        assert_eq!(registry.execute("add", json!({"amount":3})).unwrap(), 5);
        assert_eq!(registry.execute("read", json!({})).unwrap(), 5);
        assert!(registry.execute("add", json!({"amount":"bad"})).is_err());
        assert_eq!(registry.execute("read", json!({})).unwrap(), 5);
        assert!(registry.execute("missing", json!({})).is_err());
    }
}
