//! The engine check tool as seen by a real MCP client: the capability
//! guard's refusal on a vanilla session with the `set_engine` hint, the
//! per-call engine override passing the guard into the refusal for a
//! session without an IWAD, that refusal itself, and the timeout range
//! checks.
//!
//! Every test here passes whether or not a real `uzdoom` is installed:
//! the refusals all land before the engine program is looked up, so no
//! test asserts anything about the real `PATH`.

#[cfg(test)]
mod tests {
    use rmcp::RoleClient;
    use rmcp::service::RunningService;
    use serde_json::{Value, json};

    use crate::support::{call, call_err, connect};

    /// A connected client for one test.
    type Client = RunningService<RoleClient, ()>;

    /// The `engine: "uzdoom"` argument object.
    fn uzdoom_arg() -> Value {
        json!({ "engine": "uzdoom" })
    }

    /// The `timeout_seconds` argument object.
    fn timeout_arg(seconds: u32) -> Value {
        json!({ "timeout_seconds": seconds })
    }

    /// Requires `check_with_engine` at `seconds` to refuse with the named
    /// range before anything else runs.
    async fn refused_out_of_range(client: &Client, seconds: u32) {
        let (code, message, _) = call_err(client, "check_with_engine", timeout_arg(seconds)).await;
        assert_eq!(
            code, "invalid_argument",
            "timeout {seconds} is out of range"
        );
        assert!(
            message.contains("timeout_seconds") && message.contains("between 5 and 300"),
            "the message names the parameter and the range: {message}"
        );
    }

    /// Requires `check_with_engine` at `seconds` to pass the range check:
    /// the session's missing IWAD is what refuses next.
    async fn accepted_by_the_range(client: &Client, seconds: u32) {
        let (code, _, _) = call_err(client, "check_with_engine", timeout_arg(seconds)).await;
        assert_eq!(
            code, "conflict",
            "timeout {seconds} passes the range check and the IWAD refusal answers"
        );
    }

    #[tokio::test]
    async fn a_vanilla_session_is_refused_with_the_set_engine_hint() {
        let client = connect().await;
        let (code, message, hint) = call_err(&client, "check_with_engine", json!(null)).await;
        assert_eq!(code, "conflict", "the capability guard refuses");
        assert!(
            message.contains("launcher") && message.contains("Vanilla"),
            "the message names the capability and the targeted engine: {message}"
        );
        assert!(
            hint.contains("set_engine") && hint.contains("uzdoom"),
            "the hint names the session switch: {hint}"
        );
    }

    #[tokio::test]
    async fn a_per_call_engine_override_passes_the_guard_into_the_iwad_check() {
        let client = connect().await;
        let (code, message, hint) = call_err(&client, "check_with_engine", uzdoom_arg()).await;
        assert_eq!(
            code, "conflict",
            "the guard passes and the IWAD check answers"
        );
        assert!(
            message.contains("IWAD"),
            "the message names the missing base game: {message}"
        );
        assert!(
            hint.contains("open_iwad"),
            "the hint names the load tool: {hint}"
        );
    }

    #[tokio::test]
    async fn a_session_without_an_iwad_is_refused() {
        let client = connect().await;
        call(&client, "set_engine", uzdoom_arg()).await;
        let (code, message, hint) = call_err(&client, "check_with_engine", json!(null)).await;
        assert_eq!(code, "conflict", "the no-IWAD refusal");
        assert!(
            message.contains("IWAD"),
            "the message names the missing base game: {message}"
        );
        assert!(
            hint.contains("open_iwad"),
            "the hint names the load tool: {hint}"
        );
    }

    #[tokio::test]
    async fn the_timeout_range_is_checked_before_anything_else() {
        let client = connect().await;
        call(&client, "set_engine", uzdoom_arg()).await;
        refused_out_of_range(&client, 4_u32).await;
        refused_out_of_range(&client, 301_u32).await;
        accepted_by_the_range(&client, 5_u32).await;
        accepted_by_the_range(&client, 300_u32).await;
    }
}
