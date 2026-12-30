//! The `engines` tool group as seen by a real MCP client: the registry
//! listing with its inherited rows, the session's vanilla default and its
//! switch, the unknown-name refusal that lists both engines, the engine's
//! survival across an undo and a fresh archive, and the batch step it is
//! allowed to run as.

#[cfg(test)]
mod tests {
    use rmcp::RoleClient;
    use rmcp::service::RunningService;
    use serde_json::{Value, json};

    use crate::support::{call, call_err, connect};

    /// A connected client for one test.
    type Client = RunningService<RoleClient, ()>;

    /// The number of capabilities the registry knows today.
    const CAPABILITY_COUNT: usize = 14_usize;

    /// The `set_engine` argument object for a name.
    fn engine_arg(name: &str) -> Value {
        json!({ "engine": name })
    }

    /// The session's current engine, as `get_session_info` reports it.
    async fn current_engine(client: &Client) -> Value {
        call(client, "get_session_info", json!(null)).await["engine"].clone()
    }

    /// The `namespaces` array of one `list_engines` row.
    fn namespaces_of(row: &Value) -> Vec<Value> {
        row["namespaces"]
            .as_array()
            .expect("rows carry namespaces")
            .clone()
    }

    #[tokio::test]
    async fn the_session_defaults_to_vanilla() {
        let client = connect().await;
        assert_eq!(
            current_engine(&client).await,
            json!("vanilla"),
            "the info report"
        );
        let listing = call(&client, "list_engines", json!(null)).await;
        assert_eq!(listing["current"], json!("vanilla"), "the listing agrees");
    }

    #[tokio::test]
    async fn list_engines_reports_every_registered_engine_with_its_inheritance() {
        let client = connect().await;
        let listing = call(&client, "list_engines", json!(null)).await;
        let engines = listing["engines"].as_array().expect("engines is an array");
        assert_eq!(engines.len(), 2, "both registered engines");
        let vanilla = engines.first().expect("the vanilla row");
        assert_eq!(vanilla["engine"], json!("vanilla"), "the wire name");
        assert_eq!(vanilla["label"], json!("Vanilla"), "the label");
        assert_eq!(vanilla["parent"], Value::Null, "the root has no parent");
        let caps = vanilla["capabilities"]
            .as_array()
            .expect("capabilities is an array");
        assert!(caps.is_empty(), "vanilla carries no capability");
        let namespaces = namespaces_of(vanilla);
        let missing: Vec<&str> = ["doom", "heretic", "strife", "hexen"]
            .iter()
            .copied()
            .filter(|wanted| !namespaces.contains(&json!(*wanted)))
            .collect();
        assert!(
            missing.is_empty(),
            "vanilla reads every classic namespace, missing: {missing:?}"
        );
        let uzdoom = engines.get(1).expect("the uzdoom row");
        assert_eq!(uzdoom["engine"], json!("uzdoom"), "the wire name");
        assert_eq!(uzdoom["label"], json!("UZDoom"), "the label");
        assert_eq!(
            uzdoom["parent"],
            json!("vanilla"),
            "uzdoom inherits vanilla"
        );
        let uzdoom_caps = uzdoom["capabilities"]
            .as_array()
            .expect("capabilities is an array");
        assert_eq!(
            uzdoom_caps.len(),
            CAPABILITY_COUNT,
            "uzdoom carries every capability the registry knows"
        );
        assert!(
            uzdoom_caps.contains(&json!("slopes")),
            "slopes is among them"
        );
        let uzdoom_namespaces = namespaces_of(uzdoom);
        assert!(
            uzdoom_namespaces.contains(&json!("zdoom")),
            "uzdoom reads zdoom: {uzdoom_namespaces:?}"
        );
        assert!(
            uzdoom_namespaces.contains(&json!("doom")),
            "and the inherited doom namespace"
        );
    }

    #[tokio::test]
    async fn set_engine_switches_the_session_and_reports_the_swap() {
        let client = connect().await;
        let report = call(&client, "set_engine", engine_arg("uzdoom")).await;
        assert_eq!(report["engine"], json!("uzdoom"), "the new engine");
        assert_eq!(report["label"], json!("UZDoom"), "its label");
        assert_eq!(report["previous"], json!("vanilla"), "the old engine");
        let caps = report["capabilities"]
            .as_array()
            .expect("capabilities is an array");
        assert!(
            caps.contains(&json!("slopes")),
            "the new engine's capabilities"
        );
        assert_eq!(
            current_engine(&client).await,
            json!("uzdoom"),
            "get_session_info shows it"
        );
        let listing = call(&client, "list_engines", json!(null)).await;
        assert_eq!(
            listing["current"],
            json!("uzdoom"),
            "and so does the listing"
        );
    }

    #[tokio::test]
    async fn an_unknown_engine_name_is_refused_listing_both() {
        let client = connect().await;
        let (code, message, _) = call_err(&client, "set_engine", engine_arg("gzdoom")).await;
        assert_eq!(code, "invalid_argument", "unknown engine code");
        assert!(
            message.contains("\"vanilla\"") && message.contains("\"uzdoom\""),
            "the refusal lists both engines: {message}"
        );
        assert_eq!(
            current_engine(&client).await,
            json!("vanilla"),
            "the refusal changes nothing"
        );
    }

    #[tokio::test]
    async fn the_engine_survives_an_undo_and_a_fresh_archive() {
        let client = connect().await;
        call(&client, "set_engine", engine_arg("uzdoom")).await;
        call(&client, "add_lump", json!({ "name": "MARK" })).await;
        call(&client, "undo", json!({})).await;
        assert_eq!(
            current_engine(&client).await,
            json!("uzdoom"),
            "an undo does not touch the engine"
        );
        call(&client, "new_wad", json!({})).await;
        assert_eq!(
            current_engine(&client).await,
            json!("uzdoom"),
            "opening a fresh archive does not reset it"
        );
    }

    #[tokio::test]
    async fn set_engine_runs_inside_a_batch() {
        let client = connect().await;
        let report = call(
            &client,
            "run_batch",
            json!({
                "steps": [{ "tool": "set_engine", "arguments": engine_arg("uzdoom") }],
            }),
        )
        .await;
        assert_eq!(report["ok"], json!(true), "the batch runs: {report}");
        assert_eq!(
            current_engine(&client).await,
            json!("uzdoom"),
            "the step adopted the engine"
        );
    }
}
