use std::collections::BTreeSet;
use std::path::PathBuf;

use bathyal::{Bathyal, ListHitsParams};
use serde_json::Value;

fn extract_operation_ids() -> BTreeSet<String> {
    let spec_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../openapi/bathyal.json");
    let raw = std::fs::read_to_string(&spec_path).expect("read openapi/bathyal.json");
    let spec: Value = serde_json::from_str(&raw).expect("parse openapi/bathyal.json");

    let mut ops = BTreeSet::new();
    let paths = spec["paths"].as_object().expect("spec.paths object");
    for methods in paths.values() {
        let methods_obj = methods.as_object().expect("path item object");
        for (method, op) in methods_obj {
            if matches!(
                method.to_ascii_lowercase().as_str(),
                "get" | "post" | "put" | "patch" | "delete"
            ) {
                if let Some(op_id) = op.get("operationId").and_then(Value::as_str) {
                    ops.insert(op_id.to_string());
                }
            }
        }
    }
    ops
}

#[test]
fn bathyal_client_exposes_every_openapi_operation_id() {
    let spec_ops = extract_operation_ids();
    assert!(
        spec_ops.len() >= 13,
        "expected at least 13 operations in openapi/bathyal.json, got {}",
        spec_ops.len()
    );

    // Compile-time verification that every operationId + companion method exists on Bathyal.
    let _check_methods = |client: &Bathyal| {
        let search_req = bathyal::models::SearchRequest::from_query("q");
        let fetch_req = bathyal::models::FetchRequest::new("http://example.onion".into());
        let extract_req = bathyal::models::ExtractRequest::from_version_id(1);
        let create_req = bathyal::models::CreateMonitorRequest::new(
            bathyal::models::MonitorKind::Keyword,
            "acme".into(),
        );
        let update_req = bathyal::models::UpdateMonitorRequest::new();
        let hits_params = ListHitsParams::default();

        drop(client.search(&search_req));
        drop(client.fetch(&fetch_req));
        drop(client.extract(&extract_req));
        drop(client.get_version(1));
        drop(client.get_version_markdown(1));
        drop(client.create_monitor(&create_req));
        drop(client.list_monitors());
        drop(client.update_monitor("id", &update_req));
        drop(client.delete_monitor("id"));
        drop(client.rotate_monitor_secret("id"));
        drop(client.test_monitor_webhook("id"));
        drop(client.list_monitor_hits("id", &hits_params));
        drop(client.list_hits(&hits_params));
        drop(client.redeliver_hit("id", "hit_id"));

        let _search_iter = client.search_iter(search_req, 10);
        let _list_hits_iter = client.list_hits_iter(hits_params.clone(), 10);
        let _list_monitor_hits_iter = client.list_monitor_hits_iter("id", hits_params, 10);
    };

    let implemented_ops: BTreeSet<String> = [
        "search",
        "fetch",
        "extract",
        "get_version",
        "create_monitor",
        "list_monitors",
        "update_monitor",
        "delete_monitor",
        "rotate_monitor_secret",
        "test_monitor_webhook",
        "list_monitor_hits",
        "list_hits",
        "redeliver_hit",
    ]
    .into_iter()
    .map(String::from)
    .collect();

    let missing: Vec<_> = spec_ops.difference(&implemented_ops).cloned().collect();
    assert!(
        missing.is_empty(),
        "OpenAPI operationIds missing from Bathyal parity check: {missing:?}"
    );
    let extra: Vec<_> = implemented_ops.difference(&spec_ops).cloned().collect();
    assert!(
        extra.is_empty(),
        "Parity check lists operationIds not present in OpenAPI spec: {extra:?}"
    );
}
