import pathlib
src=pathlib.Path('product')
path=src/"apps/desktop/src-tauri/src/agents/chat/tests/opencode.rs"
original=path.read_text()
source=original
source=source.replace('.env("OPENCODE_CONFIG_CONTENT",r#"{"enabled_providers":[],"plugin":[],"mcp":{}}"#)', '.env("OPENCODE_CONFIG_CONTENT",std::env::var("TAUMINUS_FIXTURE_CONFIG").unwrap())')
source=source.replace("const DRAFT: &str", "const DRAFT: &str",1)
source=source.replace('let resumed = call(&app, "agent_chat_resume_raw", resume.clone()).unwrap();','''let prompt = "Please acknowledge this local receiver test";
    let reply = "Reply from the loopback endpoint.";
    call(&app, "agent_chat_send", json!({"key":raw["key"],"generation":chat["generation"],"text":prompt})).unwrap();
    let resumed = call(&app, "agent_chat_resume_raw", resume.clone()).unwrap();
    assert_eq!(resumed["conversation"],SECOND);
    assert_ne!(route(&folder,SECOND,Some("")),pid);
    let reopened = open(&resumed["key"]).unwrap();
    assert_eq!(reopened["conversation"],SECOND);
    assert_eq!(reopened["history"],json!([
        {"user":true,"text":"Question 2"},{"user":false,"text":"Saved reply 2"},
        {"user":true,"text":prompt},{"user":false,"text":reply}
    ]));
    eprintln!("T1FC780 native IPC receiver: draft preserved; agent_chat_send acknowledged once; Raw returned; same conversation and exact last reply reopened.");
    call(&app,"agent_chat_close",json!({"key":resumed["key"],"generation":reopened["generation"]})).unwrap();
}''',1)
source=source.split('    assert_eq!(resumed["conversation"], SECOND);')[0]
source=source[source.index("#[test]\n#[ignore"):].replace("native_opencode_handoff_preserves_the_displayed_turn","native_opencode_live_send_survives_raw_resume")
source=source.replace('call(&app, "agent_chat_send", json!({"key":raw["key"],"generation":chat["generation"],"text":prompt})).unwrap();', """
    use tauri::Manager as _;
    let view = app.get_webview_window("main").unwrap();
    let payload = json!({"key":raw["key"], "generation":chat["generation"], "text":prompt});
    let sending = std::thread::spawn(move || crate::ipc_tests::call_from(&view,"agent_chat_send",payload));
    let hold = PathBuf::from(std::env::var_os("TAUMINUS_RECEIVER_HOLD").unwrap());
    let deadline = std::time::Instant::now()+Duration::from_secs(40);
    while !hold.exists() {
        assert!(std::time::Instant::now()<deadline,"loopback endpoint did not receive live prompt");
        std::thread::sleep(Duration::from_millis(15));
    }
    let wait = call(&app,"agent_chat_resume_raw",resume.clone()).unwrap_err();
    assert!(wait["message"].as_str().unwrap().contains("Wait for the current OpenCode reply"));
    fs::write(hold.with_extension("release"),"release").unwrap();
    sending.join().unwrap().unwrap();
    """)
path.write_text(original+"\n"+source)
helpers=src/"apps/desktop/src-tauri/src/ipc_tests.rs"
helpers.write_text(helpers.read_text().replace("fn call_from(","pub(crate) fn call_from(",1))
print("prepared", path)
