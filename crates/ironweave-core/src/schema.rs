//! Local schema compilation shared by tool arguments and structured responses.
use serde_json::Value;

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct SchemaError(String);

pub struct SchemaValidator(jsonschema::Validator);

impl SchemaValidator {
    /// Compile once at registration. All references must be bundled in the schema.
    pub fn new(schema: &Value) -> Result<Self, SchemaError> {
        jsonschema::options()
            .with_retriever(Offline)
            .build(schema)
            .map(Self)
            .map_err(|e| SchemaError(e.to_string()))
    }

    pub fn validate(&self, value: &Value) -> Result<(), SchemaError> {
        self.0.validate(value).map_err(|e| {
            SchemaError(format!(
                "at '{}', {} (schema {})",
                e.instance_path, e, e.schema_path
            ))
        })
    }
}

struct Offline;
impl jsonschema::Retrieve for Offline {
    fn retrieve(
        &self,
        _: &jsonschema::Uri<String>,
    ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        Err("schemas must bundle their references".into())
    }
}
