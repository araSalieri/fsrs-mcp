mod common;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use common::Harness;
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

const TOOLS_LIST: &str = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#;

async fn post(app: &Router, authorization: Option<&str>, body: &str) -> (StatusCode, String) {
    let mut req = Request::post("/mcp")
        .header("host", "fsrs.tailnet.ts.net:8080")
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream");
    if let Some(a) = authorization {
        req = req.header("authorization", a);
    }
    let resp = app
        .clone()
        .oneshot(req.body(Body::from(body.to_owned())).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test]
async fn requests_without_the_right_bearer_token_get_401() {
    let app = fsrs_mcp::http::router(Harness::new().tools, "s3cret");

    for auth in [
        None,
        Some("Bearer wrong"),
        Some("Bearer s3cret-but-longer"),
        Some("s3cret"),
        Some("Basic s3cret"),
        Some("Bearer"),
    ] {
        let (status, _) = post(&app, auth, TOOLS_LIST).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{auth:?}");
    }
}

#[tokio::test]
async fn the_right_token_reaches_the_mcp_handler() {
    let app = fsrs_mcp::http::router(Harness::new().tools, "s3cret");

    let (status, _) = post(&app, Some("bearer s3cret"), TOOLS_LIST).await;
    assert_eq!(status, StatusCode::OK, "the scheme is case-insensitive");
    let (status, body) = post(&app, Some("Bearer s3cret"), TOOLS_LIST).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    let tools = v["result"]["tools"].as_array().unwrap();
    let tool = |name: &str| {
        tools
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("no {name} in {body}"))
    };
    assert_eq!(tool("list_decks")["annotations"]["readOnlyHint"], true);
    assert_eq!(tool("add_cards")["annotations"]["destructiveHint"], false);
    assert_eq!(tool("update_card")["annotations"]["destructiveHint"], false);
    assert_eq!(tool("delete_card")["annotations"]["destructiveHint"], true);
}
