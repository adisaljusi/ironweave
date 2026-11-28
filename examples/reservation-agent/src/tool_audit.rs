use ironweave::{
    ToolError, ToolOutput,
    middleware::{Middleware, PolicyContext, PolicyFuture, ToolCall, ToolNext},
};
use std::{fs::OpenOptions, io::Write, path::PathBuf};

pub(crate) struct ToolAudit(pub PathBuf);
impl Middleware for ToolAudit {
    fn wrap_tool<'a>(
        &'a self,
        _: &'a PolicyContext,
        call: &'a ToolCall<'a>,
        next: ToolNext<'a>,
    ) -> PolicyFuture<'a, ToolOutput> {
        Box::pin(async move {
            let mut log = OpenOptions::new()
                .append(true)
                .create(true)
                .open(&self.0)
                .map_err(|e| ToolError::Handler(e.to_string()))?;
            writeln!(log, "{}", call.call_id).map_err(|e| ToolError::Handler(e.to_string()))?;
            next.run().await
        })
    }
}
