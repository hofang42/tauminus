// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{app, call, create_checked_vault};
use serde_json::{Value, json};

#[test]
fn provider_token_ipc_reports_only_presence_and_respects_lock_and_removal() {
    let (app, _scratch) = app("provider-token-visibility");
    let password = "fixture vault password";
    create_checked_vault(&app, password);
    let present = |provider| call(&app, "vault_provider_token_present", json!({ "provider": provider }));
    let set = |provider, token: Option<&str>| {
        call(&app, "vault_set_provider_token", json!({ "provider": provider, "token": token }))
    };
    assert_eq!(present("github").unwrap(), false);
    assert_eq!(set("github", Some("fixture-secret")).unwrap(), Value::Null);
    assert_eq!(present("github").unwrap(), true);
    assert_eq!(present("linear").unwrap(), false);
    assert_eq!(call(&app, "identities_list", json!({})).unwrap(), json!([]));
    call(&app, "vault_lock", json!({})).unwrap();
    assert_eq!(present("github").unwrap_err()["code"], "vault_locked");
    assert_eq!(set("github", None).unwrap_err()["code"], "vault_locked");
    call(&app, "vault_unlock", json!({ "password": password })).unwrap();
    assert_eq!(present("github").unwrap(), true);
    assert_eq!(set("github", None).unwrap(), Value::Null);
    assert_eq!(present("github").unwrap(), false);
}
