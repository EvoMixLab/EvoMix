//! JSONL, orphan and permission bindings for `ToolHandle`; state transitions stay in `tools.rs`.

use agent_client_protocol::v1::schema::{
    SessionUpdate, ToolCallId, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields,
};
use serde_json::Value;

use super::{ToolHandle, lock_states};
use crate::acp::driver::DriverError;
use crate::acp::hook_types::PermissionRequestHook;
use crate::acp::pairing::PairMatch;
use crate::acp::tool_format::{text_content_blocks, tool_kind_and_title, tool_locations};

impl ToolHandle {
    /// Binds JSONL `tool_use` to an existing synthetic id (no duplicate `tool_call`) or announces it.
    ///
    /// The call belongs to `prompt_id`, unless it already has one.
    pub async fn bind_tool_use(
        &self,
        tool_use_id: &str,
        tool_name: &str,
        input: &Value,
        prompt_id: Option<&str>,
    ) -> ToolCallId {
        if let Some(existing) = self.lookup_tool_id(tool_use_id) {
            self.adopt_prompt_id(&existing.0, prompt_id);
            return existing;
        }
        if let Some(synthetic) = self.inner.pool.bind_orphan(tool_name, input, tool_use_id) {
            lock_states(&self.inner)
                .aliases
                .entry(tool_use_id.to_owned())
                .or_insert(synthetic.clone());
            self.adopt_prompt_id(&synthetic, prompt_id);
            return ToolCallId::new(synthetic);
        }
        if let Err(error) = self
            .announce_if_new(tool_use_id, tool_name, input, prompt_id)
            .await
        {
            tracing::warn!(%error, "tool call for a bound tool use was not announced");
        }
        ToolCallId::new(tool_use_id.to_owned())
    }

    /// Gives a tracked call the prompt id it does not have yet; a prompt id it already has stays.
    fn adopt_prompt_id(&self, canonical: &str, prompt_id: Option<&str>) {
        let Some(prompt_id) = prompt_id else {
            return;
        };
        if let Some(tool) = lock_states(&self.inner).tools.get_mut(canonical)
            && tool.prompt_id.is_none()
        {
            tool.prompt_id = Some(prompt_id.to_owned());
        }
    }

    /// Returns the canonical ACP `toolCallId` for a tracked raw id, or for a finished call that was retired.
    pub fn lookup_tool_id(&self, raw_id: &str) -> Option<ToolCallId> {
        let states = lock_states(&self.inner);
        let Some(canonical) = states.aliases.get(raw_id) else {
            return self
                .inner
                .pool
                .retired_canonical(raw_id)
                .map(ToolCallId::new);
        };
        states
            .tools
            .contains_key(canonical)
            .then(|| ToolCallId::new(canonical.clone()))
    }

    /// Binds an orphan JSONL `tool_use_id` to an unbound synthetic permission id for the same input.
    pub async fn bind_orphan_tool(
        &self,
        tool_use_id: &str,
        tool_name: &str,
        input: &Value,
    ) -> Option<ToolCallId> {
        if let Some(existing) = self.lookup_tool_id(tool_use_id) {
            return Some(existing);
        }
        let synthetic = self.inner.pool.bind_orphan(tool_name, input, tool_use_id)?;
        let mut states = lock_states(&self.inner);
        if states.tools.contains_key(&synthetic) || self.inner.pool.is_retired(&synthetic) {
            states
                .aliases
                .insert(tool_use_id.to_owned(), synthetic.clone());
            return Some(ToolCallId::new(synthetic));
        }
        None
    }

    /// Announces a `failed` tool for a `tool_result` that arrived before any `tool_call`, then completes it.
    pub async fn fail_orphan_tool(
        &self,
        tool_use_id: &str,
        tool_name: &str,
        input: &Value,
        failure: (&str, Option<Value>),
    ) -> ToolCallId {
        let _order = self.inner.order.lock().await;
        let (error_text, raw_output) = failure;
        if let Some(existing) = self.lookup_tool_id(tool_use_id) {
            self.complete_tool_locked(&existing.0, true, error_text, raw_output)
                .await;
            return existing;
        }
        if let Some(mut tool_call) =
            self.reserve_tool(tool_use_id, tool_name, input, ToolCallStatus::Pending, None)
        {
            tool_call = tool_call
                .status(ToolCallStatus::Failed)
                .content(text_content_blocks(error_text));
            let raw = raw_output
                .clone()
                .unwrap_or_else(|| Value::String(error_text.to_owned()));
            tool_call = tool_call.raw_output(raw);
            if let Err(error) = self
                .inner
                .updates
                .send(SessionUpdate::ToolCall(tool_call))
                .await
            {
                tracing::warn!(%error, "failed tool call update was not delivered");
            }
        }
        self.complete_tool_locked(tool_use_id, true, error_text, raw_output)
            .await;
        ToolCallId::new(tool_use_id.to_owned())
    }

    /// Pairs a `PermissionRequest` with its tool call and flushes the `tool_call` before the ACP request goes out.
    pub(crate) async fn prepare_permission(
        &self,
        hook: &PermissionRequestHook,
    ) -> Result<(String, ToolCallUpdate), DriverError> {
        let (tool_name, input) = (hook.tool_name.as_str(), &hook.tool_input);
        let matched: PairMatch = self
            .inner
            .pool
            .pair_or_fallback(&hook.session_id, tool_name, input, self.inner.pairing_wait)
            .await
            .map_err(|error| {
                DriverError::general(format!("Could not create a tool call id: {error}"))
            })?;
        let prompt_id = hook.prompt_id.as_deref();
        self.announce_if_new(&matched.tool_call_id, tool_name, input, prompt_id)
            .await?;
        // Flush barrier: the `tool_call` update must already be in the ACP FIFO before request_permission.
        self.inner.updates.flush().await?;
        let fields = self.permission_update_fields(tool_name, input);
        let id = matched.tool_call_id;
        Ok((id.clone(), ToolCallUpdate::new(id, fields)))
    }

    pub(crate) fn permission_update_fields(
        &self,
        tool_name: &str,
        input: &Value,
    ) -> ToolCallUpdateFields {
        let (kind, title) = tool_kind_and_title(tool_name, input);
        let mut fields = ToolCallUpdateFields::new()
            .status(Some(ToolCallStatus::Pending))
            .kind(Some(kind))
            .title(Some(title))
            .raw_input(Some(input.clone()));
        let locations = tool_locations(input);
        if !locations.is_empty() {
            fields = fields.locations(Some(locations));
        }
        if tool_name == "ExitPlanMode"
            && let Some(plan) = input
                .get("plan")
                .and_then(Value::as_str)
                .filter(|plan| !plan.is_empty())
        {
            fields = fields.content(Some(text_content_blocks(plan)));
        }
        fields
    }
}
