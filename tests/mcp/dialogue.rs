//! The `dialogue` tool group as seen by a real MCP client: `set_dialogue`
//! writing the `DIALOGUE` lump of a `zdoom` `UDMF` map and `get_dialogue`
//! reading the same JSON back, the merge and `replace_all` policies with
//! their counts, the empty-list lump removal, the directory order the
//! lump lands in, the undo of one step, the vanilla and binary-map
//! refusals, the path-named conversation checks and the save-and-reopen
//! round trip.

#[cfg(test)]
mod tests {
    use rmcp::RoleClient;
    use rmcp::service::RunningService;
    use serde_json::{Value, json};

    use crate::support::{call, call_err, connect, path_arg};

    /// A connected client for one test.
    type Client = RunningService<RoleClient, ()>;

    /// The merchant conversation of the worked example, exactly as the
    /// typed model serializes it: two pages, the first with a costing
    /// choice that jumps to the second, the second the goodbye. The
    /// choice's always-serialized flags (`displaycost`, `closedialog`)
    /// are spelled out so the round trip can be compared as a whole.
    fn merchant() -> Value {
        json!({
            "actor": "Merchant",
            "id": 1_u64,
            "pages": [
                {
                    "name": "Greeting",
                    "dialog": "Looking to buy?",
                    "choices": [
                        {
                            "text": "Trade",
                            "cost": [{ "item": "Gold", "amount": 10_u64 }],
                            "displaycost": false,
                            "nextpage": 2_u64,
                            "closedialog": false
                        }
                    ]
                },
                {
                    "dialog": "Fare well.",
                    "goodbye": "Until next time."
                }
            ]
        })
    }

    /// A guard conversation: one page, one dialog, no choices.
    fn guard(id: i64) -> Value {
        json!({
            "actor": "Guard",
            "id": id,
            "pages": [{ "dialog": "Move along." }]
        })
    }

    /// A fresh session targeting `uzdoom`, holding one empty `zdoom`
    /// `UDMF` map named MAP01, which is then the active map every tool
    /// defaults to.
    async fn udmf_session() -> Client {
        let client = connect().await;
        call(&client, "set_engine", json!({ "engine": "uzdoom" })).await;
        seed_map(&client).await;
        client
    }

    /// The same session without the engine switch: the vanilla default,
    /// which the dialogue guard refuses.
    async fn vanilla_udmf_session() -> Client {
        let client = connect().await;
        seed_map(&client).await;
        client
    }

    /// Stands the empty `zdoom` `UDMF` map MAP01 in the working archive.
    async fn seed_map(client: &Client) {
        call(client, "new_wad", json!({})).await;
        call(
            client,
            "create_map",
            json!({ "name": "MAP01", "format": "udmf", "namespace": "zdoom" }),
        )
        .await;
    }

    /// The `set_dialogue` argument object for one conversation list.
    fn set_args(conversations: &Value) -> Value {
        json!({ "conversations": conversations })
    }

    /// The lump names of one map's block, in directory order.
    async fn lump_names(client: &Client, map: &str) -> Vec<String> {
        let report = call(client, "get_map_lumps", json!({ "map": map })).await;
        report["lumps"]
            .as_array()
            .expect("lumps is an array")
            .iter()
            .map(|row| row["name"].as_str().expect("a lump name").to_owned())
            .collect()
    }

    #[tokio::test]
    async fn set_then_get_returns_the_same_json() {
        let client = udmf_session().await;
        let set = call(&client, "set_dialogue", set_args(&json!([merchant()]))).await;
        assert_eq!(
            set["engine"],
            json!("uzdoom"),
            "the engine the call ran against"
        );
        assert_eq!(set["map"], json!("MAP01"), "the map that was written");
        assert_eq!(set["conversations"], json!(1_u64), "the total");
        assert_eq!(set["added"], json!(1_u64), "the one fresh conversation");
        assert_eq!(set["replaced"], json!(0_u64), "nothing replaced");
        assert_eq!(set["removed"], json!(0_u64), "nothing removed");
        assert_eq!(
            set["nodes_invalidated"],
            json!(false),
            "a property edit keeps the nodes"
        );
        assert_eq!(
            set["copied_to_working"],
            json!(false),
            "the block was already the working archive's"
        );
        assert!(
            set["warnings"].as_array().is_some_and(Vec::is_empty),
            "{set}"
        );

        let get = call(&client, "get_dialogue", json!(null)).await;
        assert_eq!(get["engine"], json!("uzdoom"), "the read echoes the engine");
        assert_eq!(get["map"], json!("MAP01"), "and the map");
        assert_eq!(get["present"], json!(true), "the lump is there");
        assert_eq!(
            get["dialogue"]["namespace"],
            json!("ZDoom"),
            "the written namespace"
        );
        assert_eq!(
            get["dialogue"]["conversations"],
            json!([merchant()]),
            "the same JSON that went in"
        );
        assert!(
            get["warnings"].as_array().is_some_and(Vec::is_empty),
            "{get}"
        );
    }

    #[tokio::test]
    async fn get_without_the_lump_answers_present_false_and_an_empty_dialogue() {
        let client = udmf_session().await;
        let get = call(&client, "get_dialogue", json!(null)).await;
        assert_eq!(get["present"], json!(false), "no lump yet");
        assert_eq!(
            get["dialogue"],
            json!({}),
            "the empty dialogue carries no fields"
        );
        assert!(
            get["warnings"].as_array().is_some_and(Vec::is_empty),
            "{get}"
        );
    }

    #[tokio::test]
    async fn merge_replaces_the_matching_conversation_and_keeps_the_others() {
        let client = udmf_session().await;
        call(
            &client,
            "set_dialogue",
            set_args(&json!([merchant(), guard(2)])),
        )
        .await;
        let mut revised = merchant();
        revised["pages"][0]["dialog"] = json!("New wares today.");
        let set = call(&client, "set_dialogue", set_args(&json!([revised]))).await;
        assert_eq!(
            set["added"],
            json!(0_u64),
            "the revision matches the stored one"
        );
        assert_eq!(set["replaced"], json!(1_u64), "one conversation replaced");
        assert_eq!(
            set["conversations"],
            json!(2_u64),
            "the guard stays beside it"
        );

        let get = call(&client, "get_dialogue", json!(null)).await;
        let conversations = get["dialogue"]["conversations"]
            .as_array()
            .expect("conversations is an array");
        assert_eq!(conversations.len(), 2, "both rows are stored");
        assert_eq!(
            conversations[0], revised,
            "the stored Merchant holds the revision, in its position"
        );
        assert_eq!(conversations[1], guard(2), "the Guard row is untouched");
    }

    #[tokio::test]
    async fn merge_matches_the_actor_case_insensitively() {
        let client = udmf_session().await;
        call(&client, "set_dialogue", set_args(&json!([merchant()]))).await;
        let mut lowercase = merchant();
        lowercase["actor"] = json!("merchant");
        let set = call(&client, "set_dialogue", set_args(&json!([lowercase]))).await;
        assert_eq!(set["replaced"], json!(1_u64), "the class name folds case");
        assert_eq!(set["conversations"], json!(1_u64), "and replaces, not adds");
    }

    #[tokio::test]
    async fn replace_all_makes_the_list_the_whole_dialogue() {
        let client = udmf_session().await;
        call(
            &client,
            "set_dialogue",
            set_args(&json!([merchant(), guard(2)])),
        )
        .await;
        let set = call(
            &client,
            "set_dialogue",
            json!({ "conversations": [guard(9)], "mode": "replace_all" }),
        )
        .await;
        assert_eq!(set["added"], json!(1_u64), "the incoming row is added");
        assert_eq!(
            set["replaced"],
            json!(0_u64),
            "nothing is matched under replace_all"
        );
        assert_eq!(set["removed"], json!(2_u64), "both stored rows go");
        assert_eq!(set["conversations"], json!(1_u64), "one conversation stays");
        let get = call(&client, "get_dialogue", json!(null)).await;
        assert_eq!(
            get["dialogue"]["conversations"],
            json!([guard(9)]),
            "only the incoming list remains"
        );
    }

    #[tokio::test]
    async fn replace_all_with_an_empty_list_removes_the_lump() {
        let client = udmf_session().await;
        call(&client, "set_dialogue", set_args(&json!([merchant()]))).await;
        let set = call(
            &client,
            "set_dialogue",
            json!({ "conversations": [], "mode": "replace_all" }),
        )
        .await;
        assert_eq!(set["removed"], json!(1_u64), "the stored row goes");
        assert_eq!(set["conversations"], json!(0_u64), "the dialogue is empty");
        let get = call(&client, "get_dialogue", json!(null)).await;
        assert_eq!(get["present"], json!(false), "the lump is gone");
        assert_eq!(
            lump_names(&client, "MAP01").await,
            vec!["TEXTMAP".to_owned(), "ENDMAP".to_owned()],
            "the block is back to its bare frame"
        );
    }

    #[tokio::test]
    async fn the_lump_sits_between_textmap_and_endmap() {
        let client = udmf_session().await;
        call(&client, "set_dialogue", set_args(&json!([merchant()]))).await;
        assert_eq!(
            lump_names(&client, "MAP01").await,
            vec![
                "TEXTMAP".to_owned(),
                "DIALOGUE".to_owned(),
                "ENDMAP".to_owned()
            ],
            "the block's directory order"
        );
    }

    #[tokio::test]
    async fn one_step_is_one_undoable_edit() {
        let client = udmf_session().await;
        let set = call(&client, "set_dialogue", set_args(&json!([merchant()]))).await;
        assert_eq!(set["map"], json!("MAP01"), "the fragment names the map");
        let undo = call(&client, "undo", json!({})).await;
        assert_eq!(
            undo["undone"],
            json!(["set dialogue MAP01"]),
            "the edit carries its label"
        );
        let get = call(&client, "get_dialogue", json!(null)).await;
        assert_eq!(get["present"], json!(false), "undo takes the lump back");
        call(&client, "redo", json!({})).await;
        let redone = call(&client, "get_dialogue", json!(null)).await;
        assert_eq!(redone["present"], json!(true), "redo restores it");
        assert_eq!(
            redone["dialogue"]["conversations"],
            json!([merchant()]),
            "with the same document"
        );
    }

    #[tokio::test]
    async fn a_binary_map_refusal_names_convert_map_format() {
        let client = connect().await;
        call(&client, "new_wad", json!({})).await;
        call(&client, "create_map", json!({ "name": "MAP01" })).await;
        let (code, message, hint) = call_err(
            &client,
            "set_dialogue",
            json!({ "conversations": [merchant()], "engine": "uzdoom" }),
        )
        .await;
        assert_eq!(code, "conflict", "the map shape refuses");
        assert!(
            message.contains("MAP01") && message.contains("binary"),
            "the message names the map and its layout: {message}"
        );
        assert_eq!(
            hint, "run convert_map_format with to: \"udmf\", namespace: \"zdoom\"",
            "the shared conversion hint"
        );
        // The read side stays answerable: a binary block holds no lump.
        let get = call(&client, "get_dialogue", json!({ "engine": "uzdoom" })).await;
        assert_eq!(get["present"], json!(false), "a binary map answers no lump");
    }

    #[tokio::test]
    async fn the_vanilla_refusal_names_set_engine_and_a_per_call_value_works() {
        let client = vanilla_udmf_session().await;
        let (code, message, hint) =
            call_err(&client, "set_dialogue", set_args(&json!([merchant()]))).await;
        assert_eq!(code, "conflict", "vanilla carries no dialogue");
        assert!(
            message.contains("dialogue") && message.contains("Vanilla"),
            "the message names the capability and the engine: {message}"
        );
        assert!(
            hint.contains("set_engine") && hint.contains("uzdoom"),
            "the hint names the session switch: {hint}"
        );
        let (get_code, _, _) = call_err(&client, "get_dialogue", json!(null)).await;
        assert_eq!(get_code, "conflict", "the read refuses the same way");

        let set = call(
            &client,
            "set_dialogue",
            json!({ "conversations": [merchant()], "engine": "uzdoom" }),
        )
        .await;
        assert_eq!(set["engine"], json!("uzdoom"), "the per-call engine works");
        assert_eq!(set["added"], json!(1_u64), "and the write lands");
    }

    #[tokio::test]
    async fn a_bad_nextpage_is_refused_with_its_path() {
        let client = udmf_session().await;
        let mut leaping = merchant();
        leaping["pages"][0]["choices"][0]["nextpage"] = json!(5_u64);
        let (code, message, _) =
            call_err(&client, "set_dialogue", set_args(&json!([leaping]))).await;
        assert_eq!(code, "invalid_argument", "the range refuses");
        assert!(
            message.contains("conversations[0].pages[0].choices[0]"),
            "the refusal names the wire path: {message}"
        );
        assert!(
            message.contains("nextpage 5 is outside the conversation's 2 pages"),
            "with the value and the range: {message}"
        );
        let get = call(&client, "get_dialogue", json!(null)).await;
        assert_eq!(get["present"], json!(false), "the refusal wrote nothing");
    }

    /// Each conversation row must refuse, naming its wire path. The loop
    /// lives in a helper so the test body stays flat.
    async fn refuse_rows(client: &Client, cases: [(Value, &str); 4]) {
        for (conversations, path) in cases {
            let (code, message, _) =
                call_err(client, "set_dialogue", set_args(&conversations)).await;
            assert_eq!(code, "invalid_argument", "the row refuses: {conversations}");
            assert!(
                message.contains(path),
                "the refusal names {path}: {message}"
            );
        }
    }

    #[tokio::test]
    async fn the_conversation_checks_refuse_with_their_paths() {
        let client = udmf_session().await;
        let cases = [
            (json!([{ "pages": [] }]), "conversations[0]"),
            (
                json!([{
                    "actor": "Merchant",
                    "pages": [{ "choices": [{ "cost": [] }] }]
                }]),
                "conversations[0].pages[0].choices[0]",
            ),
            (
                json!([{
                    "actor": "Merchant",
                    "pages": [{ "choices": [{
                        "text": "Go",
                        "args": [1_u64, 2_u64, 3_u64, 4_u64, 5_u64, 6_u64]
                    }] }]
                }]),
                "conversations[0].pages[0].choices[0]",
            ),
            (
                json!([{
                    "actor": "Merchant",
                    "pages": [{ "link": 3_u64, "dialog": "Hi." }]
                }]),
                "conversations[0].pages[0]",
            ),
        ];
        refuse_rows(&client, cases).await;
    }

    #[tokio::test]
    async fn an_unknown_mode_is_refused_listing_both() {
        let client = udmf_session().await;
        let (code, message, _) = call_err(
            &client,
            "set_dialogue",
            json!({ "conversations": [], "mode": "replace" }),
        )
        .await;
        assert_eq!(code, "invalid_argument", "the unknown mode code");
        assert!(
            message.contains("\"merge\"") && message.contains("\"replace_all\""),
            "the refusal lists both modes: {message}"
        );
    }

    #[tokio::test]
    async fn a_saved_archive_reopens_with_the_same_dialogue() {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let out = dir.path().join("dialogue.wad");
        let client = udmf_session().await;
        call(
            &client,
            "set_dialogue",
            set_args(&json!([merchant(), guard(2)])),
        )
        .await;
        call(&client, "save_wad", path_arg(&out)).await;
        call(&client, "open_wad", path_arg(&out)).await;
        let get = call(&client, "get_dialogue", json!(null)).await;
        assert_eq!(get["present"], json!(true), "the lump survived the save");
        assert_eq!(
            get["dialogue"]["conversations"],
            json!([merchant(), guard(2)]),
            "with both conversations intact"
        );
        assert_eq!(
            lump_names(&client, "MAP01").await,
            vec![
                "TEXTMAP".to_owned(),
                "DIALOGUE".to_owned(),
                "ENDMAP".to_owned()
            ],
            "and the block's order"
        );
    }

    /// Whether `text` names the pageless conversation and its missing
    /// pages.
    fn names_pageless_gap(text: &str) -> bool {
        text.contains("conversations[0]") && text.contains("no pages")
    }

    /// Whether any warning names the pageless conversation and its
    /// missing pages. A helper so the test body carries no nested closure.
    fn warns_pageless(warnings: &[Value]) -> bool {
        warnings
            .iter()
            .any(|warning| warning.as_str().is_some_and(names_pageless_gap))
    }

    #[tokio::test]
    async fn the_checks_warn_rather_than_refuse() {
        let client = udmf_session().await;
        let pageless = json!({ "actor": "Merchant", "pages": [] });
        let set = call(&client, "set_dialogue", set_args(&json!([pageless]))).await;
        let warnings = set["warnings"].as_array().expect("warnings is an array");
        assert!(
            warns_pageless(warnings),
            "the pageless conversation warns: {warnings:?}"
        );
        let get = call(&client, "get_dialogue", json!(null)).await;
        assert_eq!(
            get["warnings"], set["warnings"],
            "the read reports the same warnings"
        );
    }
}
