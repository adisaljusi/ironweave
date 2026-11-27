use serde_json::Value;

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentKind {
    Text,
    Image,
    Refusal,
    ToolCall,
    ToolResult,
    HostedTool,
    ProviderExtension,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum ContentBlock {
    Text(String),
    Image {
        media_type: String,
        data: Vec<u8>,
    },
    Refusal(String),
    /// A complete request to run a local tool. Its arguments still need tool validation.
    ToolCall {
        call_id: String,
        name: String,
        arguments: Value,
    },
    ToolResult {
        call_id: String,
        output: String,
    },
    /// A provider-operated tool's outcome. The host can inspect it without dispatching a tool.
    HostedTool {
        provider: String,
        kind: String,
        id: String,
        data: Value,
    },
    /// A block whose structure belongs to the named provider.
    ProviderExtension {
        provider: String,
        kind: String,
        data: Value,
    },
}

impl ContentBlock {
    pub const fn kind(&self) -> ContentKind {
        match self {
            Self::Text(_) => ContentKind::Text,
            Self::Image { .. } => ContentKind::Image,
            Self::Refusal(_) => ContentKind::Refusal,
            Self::ToolCall { .. } => ContentKind::ToolCall,
            Self::ToolResult { .. } => ContentKind::ToolResult,
            Self::HostedTool { .. } => ContentKind::HostedTool,
            Self::ProviderExtension { .. } => ContentKind::ProviderExtension,
        }
    }

    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub role: Role,
    /// Blocks in presentation order.
    pub content: Vec<ContentBlock>,
}

impl Message {
    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            content: vec![ContentBlock::text(text)],
        }
    }
}
