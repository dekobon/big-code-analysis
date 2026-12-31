// Sibling-file integration-style tests for the `web::server` routes
// and helpers, wired in via `#[path = "server_tests.rs"] mod tests;`
// so the production `server.rs` stays under the `bca check` per-file
// metric caps. The `./**/*_tests.rs` rule in `.bcaignore` keeps this
// file out of the self-scan walker.

use actix_web::web::Bytes;
use actix_web::{ResponseError as _, http::StatusCode, http::header::ContentType, test};
use pretty_assertions::assert_eq;
use serde_json::json;
use serde_json::value::Value;
use tracing_test::traced_test;

use super::*;
use big_code_analysis::MetricsError;

/// Generous body limit for tests that are not exercising the 413 path.
const TEST_MAX_BODY_SIZE: usize = 1_024 * 1_024 * 4;

fn test_config() -> web::Data<ParseConfig> {
    test_config_with_body_limit(TEST_MAX_BODY_SIZE)
}

fn test_config_with_body_limit(max_body_size: usize) -> web::Data<ParseConfig> {
    web::Data::new(ParseConfig {
        timeout: None,
        semaphore: Arc::new(Semaphore::new(4)),
        orphaned_tasks: Arc::new(AtomicUsize::new(0)),
        max_orphaned_tasks: 64,
        max_body_size,
    })
}

fn test_config_with_timeout(d: Duration) -> web::Data<ParseConfig> {
    web::Data::new(ParseConfig {
        timeout: Some(d),
        semaphore: Arc::new(Semaphore::new(4)),
        orphaned_tasks: Arc::new(AtomicUsize::new(0)),
        max_orphaned_tasks: 64,
        max_body_size: TEST_MAX_BODY_SIZE,
    })
}

async fn assert_error_sanitized(result: Result<String, ParseError>) {
    let err = result.unwrap_err();
    let resp = err.error_response();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    // The 500 now carries the uniform `{error, id}` JSON body (#639), not
    // a bare `text/plain` string.
    assert_eq!(
        resp.headers().get(http::header::CONTENT_TYPE).unwrap(),
        "application/json"
    );
    let body = actix_web::body::to_bytes(resp.into_body()).await.unwrap();
    let body_str = String::from_utf8_lossy(&body);
    assert!(
        !body_str.contains("BlockingError"),
        "response body must not contain BlockingError: {body_str}"
    );
    assert!(
        !body_str.contains("panicked"),
        "response body must not contain panic details: {body_str}"
    );
    assert!(
        !body_str.contains("secret internal detail"),
        "response body must not contain the panic message: {body_str}"
    );
    let parsed: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(parsed["error"], json!("Internal server error"));
}

#[actix_rt::test]
async fn test_web_ping() {
    let app =
        test::init_service(App::new().service(web::resource("/ping").route(web::get().to(ping))))
            .await;
    let req = test::TestRequest::with_uri("/ping").to_request();
    let resp = test::call_service(&app, req).await;

    assert_eq!(resp.status(), StatusCode::OK);
}

#[actix_rt::test]
async fn test_web_ast() {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/ast")
                .guard(guard::Header("content-type", "application/json"))
                .route(web::post().to(ast_parser)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/ast")
        .set_json(AstPayload {
            id: "1234".to_string(),
            file_name: "foo.c".to_string(),
            code: "int x = 1;".to_string(),
            comment: false,
            span: true,
        })
        .to_request();

    let res: Value = test::call_and_read_body_json(&app, req).await;
    // field_name values mirror the C grammar: `declaration` names its
    // `type` and `declarator` fields, `init_declarator` names its
    // `declarator` and `value` fields. Anonymous tokens (`=`, `;`)
    // carry no field name. Regression coverage for #244. Span is a flat
    // named object `{start_line, start_col, end_line, end_col, start_byte,
    // end_byte}` (#535, byte offsets added in #727). The fixture is
    // single-line ASCII, so a 1-based column maps directly to a 0-based
    // byte offset: start_byte = start_col - 1, end_byte = end_col - 1.
    let span = |sr, sc, er, ec| {
        json!({
            "start_line": sr, "start_col": sc, "end_line": er, "end_col": ec,
            "start_byte": sc - 1, "end_byte": ec - 1,
        })
    };
    let expected = json!({
        "id": "1234",
        // The /ast envelope echoes the resolved language slug, matching the
        // other analysis endpoints (#654). Since #721 `.c` resolves to the
        // dedicated C grammar (`LANG::C`, slug `c`); C++ headers and
        // sources stay on `LANG::Cpp`.
        "language": "c",
        "root": {
            "type": "translation_unit",
            "value": "",
            "span": span(1, 1, 1, 11),
            "field_name": null,
            "children": [
                {
                    "type": "declaration",
                    "value": "",
                    "span": span(1, 1, 1, 11),
                    "field_name": null,
                    "children": [
                        {
                            "type": "primitive_type",
                            "value": "int",
                            "span": span(1, 1, 1, 4),
                            "field_name": "type",
                            "children": []
                        },
                        {
                            "type": "init_declarator",
                            "value": "",
                            "span": span(1, 5, 1, 10),
                            "field_name": "declarator",
                            "children": [
                                {
                                    "type": "identifier",
                                    "value": "x",
                                    "span": span(1, 5, 1, 6),
                                    "field_name": "declarator",
                                    "children": []
                                },
                                {
                                    "type": "=",
                                    "value": "=",
                                    "span": span(1, 7, 1, 8),
                                    "field_name": null,
                                    "children": []
                                },
                                {
                                    "type": "number_literal",
                                    "value": "1",
                                    "span": span(1, 9, 1, 10),
                                    "field_name": "value",
                                    "children": []
                                }
                            ]
                        },
                        {
                            "type": ";",
                            "value": ";",
                            "span": span(1, 10, 1, 11),
                            "field_name": null,
                            "children": []
                        }
                    ]
                }
            ]
        }
    });
    assert_eq!(res, expected);
}

/// Collects every `type` in a rendered `/ast` tree, depth-first.
fn ast_node_types(node: &Value, out: &mut Vec<String>) {
    if let Some(kind) = node["type"].as_str() {
        out.push(kind.to_owned());
    }
    if let Some(children) = node["children"].as_array() {
        for child in children {
            ast_node_types(child, out);
        }
    }
}

/// The first Tcl coverage `/ast` has had, pinning the shape #1381
/// changed: a `proc` body is a `braced_word` that keeps its children, so
/// the commands inside it are nodes of their own rather than collapsing
/// into one verbatim leaf.
///
/// Asserted structurally rather than as a whole-tree `json!` literal —
/// the claim is that the body has a command subtree, and a full literal
/// would pin every unrelated detail of the Tcl grammar with it.
#[actix_rt::test]
async fn test_web_ast_tcl_script_body_keeps_its_children() {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/ast")
                .guard(guard::Header("content-type", "application/json"))
                .route(web::post().to(ast_parser)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/ast")
        .set_json(AstPayload {
            id: "tcl-1".to_string(),
            file_name: "foo.tcl".to_string(),
            code: "proc f {} {\n    puts hi\n}\n".to_string(),
            comment: false,
            span: true,
        })
        .to_request();

    let res: Value = test::call_and_read_body_json(&app, req).await;
    assert_eq!(res["language"], json!("tcl"));

    let mut types = Vec::new();
    ast_node_types(&res["root"], &mut types);
    assert!(
        types.iter().any(|kind| kind == "procedure"),
        "the `proc` must render as its own construct: {types:?}"
    );
    // The load-bearing one: a flattened body would leave the
    // `braced_word` childless, so the `puts` command would not appear at
    // all. Its presence is what says the body kept its children.
    assert!(
        types.iter().any(|kind| kind == "command"),
        "the body's `puts` must survive as a command node, not be \
         flattened into the braced_word leaf: {types:?}"
    );
}

/// Deeply-braced Tcl reaches `MAX_AST_SERIALIZE_DEPTH` where no other
/// language in the corpus does, because a script body that keeps its
/// children costs roughly four `AstNode` levels per brace (#1381).
///
/// What this pins is that the bound *holds*: the request fails with the
/// uniform error body rather than overflowing serde's native stack,
/// which aborts the process rather than raising a catchable panic
/// (#1056). The depth message itself never reaches the client —
/// `Format::encode` collapses the serializer error — so the observable
/// contract is the 500 and its `serialize_failed` token.
#[actix_rt::test]
async fn test_web_ast_deeply_braced_tcl_errors_rather_than_aborting() {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/ast")
                .guard(guard::Header("content-type", "application/json"))
                .route(web::post().to(ast_parser)),
        ),
    )
    .await;

    // `eval` takes a script in every argument, so each level keeps its
    // children: `command` -> `word_list` -> `braced_word` -> `command`.
    // 250 levels is comfortably past the 512-level bound at ~3 levels
    // each, and still a ~1.5 KB payload.
    let depth = 250;
    let mut code = String::new();
    for _ in 0..depth {
        code.push_str("eval {");
    }
    code.push_str("puts hi");
    for _ in 0..depth {
        code.push('}');
    }
    code.push('\n');

    let req = test::TestRequest::post()
        .uri("/ast")
        .set_json(AstPayload {
            id: "tcl-deep".to_string(),
            file_name: "deep.tcl".to_string(),
            code,
            comment: false,
            span: true,
        })
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_eq!(
        resp.status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "a tree past the serialize bound must fail the request, not the \
         process",
    );
    let body = test::read_body(resp).await;
    assert_uniform_error_body(&body, "tcl-deep");
    let parsed: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        parsed["error_kind"],
        json!("serialize_failed"),
        "the depth breach must surface as the serialize_failed token",
    );
}

#[actix_rt::test]
async fn test_web_ast_string() {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/ast")
                .guard(guard::Header("content-type", "application/json"))
                .route(web::post().to(ast_parser)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/ast")
        .set_json(AstPayload {
            id: "1234".to_string(),
            file_name: "foo.js".to_string(),
            code: "var x = \"hello world\";".to_string(),
            comment: false,
            span: true,
        })
        .to_request();

    let res: Value = test::call_and_read_body_json(&app, req).await;
    // field_name values mirror the JS grammar: `variable_declarator`
    // names its `name` and `value` children; `variable_declaration`
    // and its `var` keyword / `;` token are unnamed. Regression
    // coverage for #244. Span is a flat named object (#535) with byte
    // offsets (#727). The fixture is single-line ASCII, so a 1-based
    // column maps directly to a 0-based byte offset.
    let span = |sr, sc, er, ec| {
        json!({
            "start_line": sr, "start_col": sc, "end_line": er, "end_col": ec,
            "start_byte": sc - 1, "end_byte": ec - 1,
        })
    };
    let expected = json!({
        "id": "1234",
        // /ast echoes the resolved language slug (#654); `foo.js` is
        // upstream `javascript` (#507).
        "language": "javascript",
        "root": {"children": [{"children": [{"children": [],
                                             "field_name": null,
                                             "span": span(1, 1, 1, 4),
                                             "value": "var",
                                             "type": "var"},
                                            {"children": [{"children": [],
                                                           "field_name": "name",
                                                           "span": span(1, 5, 1, 6),
                                                           "value": "x",
                                                           "type": "identifier"},
                                                          {"children": [],
                                                           "field_name": null,
                                                           "span": span(1, 7, 1, 8),
                                                           "value": "=",
                                                           "type": "="},
                                                          {"children": [],
                                                           "field_name": "value",
                                                           "span": span(1, 9, 1, 22),
                                                           "value": "\"hello world\"",
                                                           "type": "string"}],
                                             "field_name": null,
                                             "span": span(1, 5, 1, 22),
                                             "value": "",
                                             "type": "variable_declarator"},
                                            {"children": [],
                                             "field_name": null,
                                             "span": span(1, 22, 1, 23),
                                             "value": ";",
                                             "type": ";"}],
                               "field_name": null,
                               "span": span(1, 1, 1, 23),
                               "value": "",
                               "type": "variable_declaration"}],
                 "field_name": null,
                 "span": span(1, 1, 1, 23),
                 "value": "",
                 "type": "program"}
    });
    assert_eq!(res, expected);
}

#[actix_rt::test]
async fn test_web_comment_json() {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/comment")
                .guard(guard::Header("content-type", "application/json"))
                .route(web::post().to(comment_removal_json)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/comment")
        .set_json(WebCommentPayload {
            id: "1234".to_string(),
            file_name: "foo.c".to_string(),
            code: "int x = 1; // hello".to_string(),
        })
        .to_request();

    let res: Value = test::call_and_read_body_json(&app, req).await;
    // The JSON variant returns `code` as a string equal to the stripped
    // source — not a serde byte array (#629). The comment is gone and the
    // declaration survives, so assert both presence and absence.
    let expected = json!({
        "id": "1234",
        "language": "c",
        "code": "int x = 1; ",
    });

    assert_eq!(res, expected);
    let code = res["code"].as_str().expect("code is a JSON string");
    assert!(code.contains("int x = 1;"), "declaration survives");
    assert!(!code.contains("hello"), "comment removed");
}

#[actix_rt::test]
async fn test_web_comment_json_invalid() {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/comment")
                .guard(guard::Header("content-type", "application/json"))
                .route(web::post().to(comment_removal_json)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/comment")
        .set_json(WebCommentPayload {
            id: "1234".to_string(),
            file_name: "foo.unexisting_extension".to_string(),
            code: "int x = 1; // hello".to_string(),
        })
        .to_request();

    // Unknown extension is an unprocessable entity, not a missing route:
    // the route matched and the body parsed (issue #634).
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let res: Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
    let expected = json!({
        "id": "1234",
        "error": UNSUPPORTED_LANGUAGE,
        "error_kind": "unsupported_language",
    });

    assert_eq!(res, expected);
}

#[actix_rt::test]
async fn test_web_comment_json_no_comment() {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/comment")
                .guard(guard::Header("content-type", "application/json"))
                .route(web::post().to(comment_removal_json)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/comment")
        .set_json(WebCommentPayload {
            id: "1234".to_string(),
            file_name: "foo.c".to_string(),
            code: "int x = 1;".to_string(),
        })
        .to_request();

    let res: Value = test::call_and_read_body_json(&app, req).await;

    // No comment in the code, so `code` is the empty string — the success
    // envelope stays uniform with a non-empty result (#558) and the JSON
    // variant reports it as a string, not a byte array (#629).
    let expected = json!({
        "id": "1234",
        "language": "c",
        "code": "",
    });

    assert_eq!(res, expected);
}

#[actix_rt::test]
async fn test_web_comment_plain() {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/comment")
                .guard(guard::Header("content-type", "application/octet-stream"))
                .route(web::post().to(comment_removal_plain)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/comment?file_name=foo.c")
        .insert_header(ContentType::octet_stream())
        .set_payload("int x = 1; // hello")
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);

    let res = test::read_body(resp).await;
    let expected = Bytes::from_static(b"int x = 1; ");

    assert_eq!(res, expected);
}

#[actix_rt::test]
async fn test_web_comment_plain_invalid() {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/comment")
                .guard(guard::Header("content-type", "application/octet-stream"))
                .route(web::post().to(comment_removal_plain)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/comment?file_name=foo.unexisting_extension")
        .insert_header(ContentType::octet_stream())
        .set_payload("int x = 1; // hello")
        .to_request();

    let resp = test::call_service(&app, req).await;
    // Unknown extension -> 422, not 404: the route matched (issue #634).
    assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // Errors on the octet-stream endpoint now use the uniform JSON
    // `{error, id}` body (#541), not a bare `text/plain` string.
    let body: Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
    let expected = json!({
        "error": UNSUPPORTED_LANGUAGE,
        "error_kind": "unsupported_language",
        "id": "",
    });

    assert_eq!(body, expected);
}

#[actix_rt::test]
async fn test_web_comment_plain_no_comment() {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/comment")
                .guard(guard::Header("content-type", "application/octet-stream"))
                .route(web::post().to(comment_removal_plain)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/comment?file_name=foo.c")
        .insert_header(ContentType::octet_stream())
        .set_payload("int x = 1;")
        .to_request();

    let resp = test::call_service(&app, req).await;
    // No comments to strip now returns `200` with an empty body, mirroring
    // the JSON variant's `200 {code: []}` rather than `204` (#558).
    assert_eq!(resp.status(), StatusCode::OK);

    let res = test::read_body(resp).await;
    let expected = Bytes::from_static(b"");

    assert_eq!(res, expected);
}

/// Empty-result parity (#558): an input with no removable comments must
/// return the *same* status code across both content-type variants, with
/// a uniform empty payload (JSON `{code: ""}`, octet-stream empty body).
#[actix_rt::test]
async fn test_web_comment_empty_result_parity() {
    let json_app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/comment")
                .guard(guard::Header("content-type", "application/json"))
                .route(web::post().to(comment_removal_json)),
        ),
    )
    .await;
    let json_req = test::TestRequest::post()
        .uri("/comment")
        .set_json(WebCommentPayload {
            id: "1234".to_string(),
            file_name: "foo.c".to_string(),
            code: "int x = 1;".to_string(),
        })
        .to_request();
    let json_resp = test::call_service(&json_app, json_req).await;
    let json_status = json_resp.status();
    let json_body: Value =
        serde_json::from_slice(&test::read_body(json_resp).await).expect("JSON body");

    let plain_app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/comment")
                .guard(guard::Header("content-type", "application/octet-stream"))
                .route(web::post().to(comment_removal_plain)),
        ),
    )
    .await;
    let plain_req = test::TestRequest::post()
        .uri("/comment?file_name=foo.c")
        .insert_header(ContentType::octet_stream())
        .set_payload("int x = 1;")
        .to_request();
    let plain_resp = test::call_service(&plain_app, plain_req).await;
    let plain_status = plain_resp.status();
    let plain_body = test::read_body(plain_resp).await;

    // Both variants agree on the status code for the empty result.
    assert_eq!(json_status, StatusCode::OK);
    assert_eq!(plain_status, StatusCode::OK);
    assert_eq!(json_status, plain_status);

    // Both variants agree on what "empty" looks like: the JSON `code`
    // key is the empty string (#629); the octet-stream body is empty bytes.
    assert_eq!(
        json_body,
        json!({ "id": "1234", "language": "c", "code": "" })
    );
    assert_eq!(plain_body, Bytes::from_static(b""));
}

// Inspired from https://hg.mozilla.org/mozilla-central/file/9b2a99adc05e53cd4010de512f50118594756650/extensions/java/xpcom/tests/testparams/TestParams.java#l64.
#[actix_rt::test]
async fn test_web_comment_plain_bad_chars() {
    let bad_bytes: &[u8] = &[142, 137, 138, 136, 140, 141, 10];
    let input_vec = [b"/*char*/s: ", bad_bytes].concat();
    let output_vec = [b"s: ", bad_bytes].concat();

    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/comment")
                .guard(guard::Header("content-type", "application/octet-stream"))
                .route(web::post().to(comment_removal_plain)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/comment?file_name=foo.java")
        .insert_header(ContentType::octet_stream())
        .set_payload(input_vec)
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);

    let res = test::read_body(resp).await;

    assert_eq!(res, output_vec);
}

#[actix_rt::test]
async fn test_web_comment_plain_cpp() {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/comment")
                .guard(guard::Header("content-type", "application/octet-stream"))
                .route(web::post().to(comment_removal_plain)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/comment?file_name=foo.cpp")
        .insert_header(ContentType::octet_stream())
        .set_payload("int x = 1; // hello")
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);

    let res = test::read_body(resp).await;
    let expected = Bytes::from_static(b"int x = 1; ");

    assert_eq!(res, expected);
}

/// Guard-rejection regression: the production `/comment` plain route
/// requires `application/octet-stream`. A `text/plain` request must not
/// hit `comment_removal_plain`; it should fall through to the default
/// 404 because no service matches. See issue #294.
#[actix_rt::test]
async fn test_web_comment_plain_rejects_text_plain() {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/comment")
                .guard(guard::Header("content-type", "application/octet-stream"))
                .route(web::post().to(comment_removal_plain)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/comment?file_name=foo.c")
        .insert_header(ContentType::plaintext())
        .set_payload("int x = 1; // hello")
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[actix_rt::test]
async fn test_web_metrics_json() {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/metrics")
                .guard(guard::Header("content-type", "application/json"))
                .route(web::post().to(metrics_json)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/metrics")
        .set_json(WebMetricsPayload {
            id: "1234".to_string(),
            file_name: "test.py".to_string(),
            code: "# -*- Mode: Objective-C++; tab-width: 2; indent-tabs-mode: nil; c-basic-offset: 2 -*-\n\ndef foo():\n    pass\n".to_string(),
            scope: Scope::Full,
        })
        .to_request();

    let res: Value = test::call_and_read_body_json(&app, req).await;
    // The single root space sits under `root` (not the misleading plural
    // `spaces`); its own nested `spaces` list holds the children (#638).
    // expected mi: V = 5·log2(5), L = ploc = 2, G = 2 at the root and 1 in
    // `foo`; the root's comment ratio is cloc / sloc = 1/4, so its `sei`
    // adds 50·sin(√0.6), and `foo` has no comment, so `sei == original`.
    let expected = json!({
        "id": "1234",
        "language": "python",
        "root": {"kind": "unit",
                   "start_line": 1,
                   "end_line": 4,
                   "metrics": {"cyclomatic": {"sum": 2, "value": 1, "average": 1.0, "min":1, "max":1, "modified": {"sum": 2, "value": 1, "average": 1.0, "min":1, "max":1}},
                               "cognitive": {"sum": 0, "value": 0, "average": 0.0, "min":0, "max":0},
                               "nargs": {"function_args": 0, "function_args_average": 0.0, "closure_args": 0, "closure_args_average": 0.0, "total": 0, "value": 0, "average": 0.0, "closure_args_max": 0, "closure_args_min": 0, "function_args_max": 0, "function_args_min": 0},
                               "nexits": {"sum": 0, "average": 0.0,"min":0,"max":0},
                               "halstead": {"bugs": 0.002_712_967_490_108_627,
                                            "difficulty": 2.0,
                                            "effort": 23.219_280_948_873_62,
                                            "length": 5,
                                            "estimated_program_length": 8.0,
                                            "purity_ratio": 1.6,
                                            "level": 0.5,
                                            "total_operands": 1,
                                            "total_operators": 4,
                                            "vocabulary": 5,
                                            "time": 1.289_960_052_715_201,
                                            "unique_operands": 1,
                                            "unique_operators": 4,
                                            "volume": 11.609_640_474_436_81},
                               "loc": {"cloc": 1, "ploc": 2, "lloc": 1, "sloc": 4, "blank": 1, "cloc_average": 0.5, "ploc_average": 1.0, "lloc_average": 0.5, "sloc_average": 2.0, "blank_average": 0.5, "cloc_min": 0, "ploc_min": 2, "lloc_min": 1, "sloc_min": 2, "blank_min": 0, "cloc_max": 1, "ploc_max": 2, "lloc_max": 1, "sloc_max": 4, "blank_max": 1, "dloc": 0, "dloc_average": 0.0, "dloc_min": 0, "dloc_max": 0},
                               "nom": {"functions": 1, "closures": 0, "functions_average": 0.5, "closures_average": 0.0, "total": 1, "average": 0.5, "closures_min": 0, "closures_max": 0, "functions_min": 0, "functions_max": 1},
                               "tokens": {"tokens": 6, "average": 3.0, "min": 0, "max": 6},
                               "mi": {"original": 146.561_469_367_545_93,
                                      "sei": 181.532_862_890_718_38,
                                      "visual_studio": 85.708_461_618_447_91},
                               "abc": {"assignments": 0, "branches": 0, "conditions": 0, "magnitude": 0.0, "value": 0.0, "assignments_average": 0.0, "branches_average": 0.0, "conditions_average": 0.0, "assignments_min": 0, "assignments_max": 0, "branches_min": 0, "branches_max": 0, "conditions_min": 0, "conditions_max": 0},
                               "wmc": {"class_wmc_sum": 0, "interface_wmc_sum": 0, "total": 0},
                               "npm": {"class_npm_sum": 0, "interface_npm_sum": 0, "class_methods": 0, "interface_methods": 0, "class_coa": 0.0, "interface_coa": 0.0, "total": 0, "total_methods": 0, "coa": 0.0},
                               "npa": {"class_npa_sum": 0, "interface_npa_sum": 0, "class_attributes": 0, "interface_attributes": 0, "class_cda": 0.0, "interface_cda": 0.0, "total": 0, "total_attributes": 0, "cda": 0.0}},
                   "name": "test.py",
                   "spaces": [{"kind": "function",
                               "start_line": 3,
                               "end_line": 4,
                               "metrics": {"cyclomatic": {"sum": 1, "value": 1, "average": 1.0, "min":1, "max":1, "modified": {"sum": 1, "value": 1, "average": 1.0, "min":1, "max":1}},
                                           "cognitive": {"sum": 0, "value": 0, "average": 0.0 , "min":0, "max":0},
                                           "nargs": {"function_args": 0, "function_args_average": 0.0, "closure_args": 0, "closure_args_average": 0.0, "total": 0, "value": 0, "average": 0.0, "closure_args_max": 0, "closure_args_min": 0, "function_args_max": 0, "function_args_min": 0},
                                           "nexits": {"sum": 0, "average": 0.0,"min":0,"max":0},
                                           "halstead": {"bugs": 0.002_712_967_490_108_627,
                                                        "difficulty": 2.0,
                                                        "effort": 23.219_280_948_873_62,
                                                        "length": 5,
                                                        "estimated_program_length": 8.0,
                                                        "purity_ratio": 1.6,
                                                        "level": 0.5,
                                                        "total_operands": 1,
                                                        "total_operators": 4,
                                                        "vocabulary": 5,
                                                        "time": 1.289_960_052_715_201,
                                                        "unique_operands": 1,
                                                        "unique_operators": 4,
                                                        "volume": 11.609_640_474_436_81},
                                           "loc": {"cloc": 0, "ploc": 2, "lloc": 1, "sloc": 2, "blank": 0, "cloc_average": 0.0, "ploc_average": 2.0, "lloc_average": 1.0, "sloc_average": 2.0, "blank_average": 0.0, "cloc_min": 0, "ploc_min": 2, "lloc_min": 1, "sloc_min": 2, "blank_min": 0, "cloc_max": 0, "ploc_max": 2, "lloc_max": 1, "sloc_max": 2, "blank_max": 0, "dloc": 0, "dloc_average": 0.0, "dloc_min": 0, "dloc_max": 0},
                                           "nom": {"functions": 1, "closures": 0, "functions_average": 1.0, "closures_average": 0.0, "total": 1, "average": 1.0, "closures_min": 0, "closures_max": 0, "functions_min": 1, "functions_max": 1},
                                           "tokens": {"tokens": 6, "average": 6.0, "min": 6, "max": 6},
                                           "mi": {"original": 146.791_469_367_545_94,
                                                  "sei": 146.791_469_367_545_94,
                                                  "visual_studio": 85.842_964_542_424_53},
                                           "abc": {"assignments": 0, "branches": 0, "conditions": 0, "magnitude": 0.0, "value": 0.0, "assignments_average": 0.0, "branches_average": 0.0, "conditions_average": 0.0, "assignments_min": 0, "assignments_max": 0, "branches_min": 0, "branches_max": 0, "conditions_min": 0, "conditions_max": 0}},
                               "name": "foo",
                               "spaces": []}]}
    });

    assert_eq!(res, expected);
}

#[actix_rt::test]
async fn test_web_metrics_json_unit() {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/metrics")
                .guard(guard::Header("content-type", "application/json"))
                .route(web::post().to(metrics_json)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/metrics")
        .set_json(WebMetricsPayload {
            id: "1234".to_string(),
            file_name: "test.py".to_string(),
            code: "def foo():\n    pass\n".to_string(),
            scope: Scope::File,
        })
        .to_request();

    let res: Value = test::call_and_read_body_json(&app, req).await;
    // `scope: File` returns only the file-level root (no nested children),
    // emitted under the `root` envelope key (#638).
    let expected = json!({
        "id": "1234",
        "language": "python",
        "root": {"kind": "unit",
                   "start_line": 1,
                   "end_line": 2,
                   "metrics": {"cyclomatic": {"sum": 2, "value": 1, "average": 1.0, "min":1, "max":1, "modified": {"sum": 2, "value": 1, "average": 1.0, "min":1, "max":1}},
                               "cognitive": {"sum": 0, "value": 0, "average": 0.0 , "min":0, "max":0},
                               "nargs": {"function_args": 0, "function_args_average": 0.0, "closure_args": 0, "closure_args_average": 0.0, "total": 0, "value": 0, "average": 0.0, "closure_args_max": 0, "closure_args_min": 0, "function_args_max": 0, "function_args_min": 0},
                               "nexits": {"sum": 0, "average": 0.0,"min":0,"max":0},
                               "halstead": {"bugs": 0.002_712_967_490_108_627,
                                            "difficulty": 2.0,
                                            "effort": 23.219_280_948_873_62,
                                            "length": 5,
                                            "estimated_program_length": 8.0,
                                            "purity_ratio": 1.6,
                                            "level": 0.5,
                                            "total_operands": 1,
                                            "total_operators": 4,
                                            "vocabulary": 5,
                                            "time": 1.289_960_052_715_201,
                                            "unique_operands": 1,
                                            "unique_operators": 4,
                                            "volume": 11.609_640_474_436_81},
                               "loc": {"cloc": 0, "ploc": 2, "lloc": 1, "sloc": 2, "blank": 0, "cloc_average": 0.0, "ploc_average": 1.0, "lloc_average": 0.5, "sloc_average": 1.0, "blank_average": 0.0, "cloc_min": 0, "ploc_min": 2, "lloc_min": 1, "sloc_min": 2, "blank_min": 0, "cloc_max": 0, "ploc_max": 2, "lloc_max": 1, "sloc_max": 2, "blank_max": 0, "dloc": 0, "dloc_average": 0.0, "dloc_min": 0, "dloc_max": 0},
                               "nom": {"functions": 1, "closures": 0, "functions_average": 0.5, "closures_average": 0.0, "total": 1, "average": 0.5, "closures_min": 0, "closures_max": 0, "functions_min": 0, "functions_max": 1},
                               "tokens": {"tokens": 6, "average": 3.0, "min": 0, "max": 6},
                               "mi": {"original": 146.561_469_367_545_93,
                                      "sei": 146.561_469_367_545_93,
                                      "visual_studio": 85.708_461_618_447_91},
                               "abc": {"assignments": 0, "branches": 0, "conditions": 0, "magnitude": 0.0, "value": 0.0, "assignments_average": 0.0, "branches_average": 0.0, "conditions_average": 0.0, "assignments_min": 0, "assignments_max": 0, "branches_min": 0, "branches_max": 0, "conditions_min": 0, "conditions_max": 0},
                               "wmc": {"class_wmc_sum": 0, "interface_wmc_sum": 0, "total": 0},
                               "npm": {"class_npm_sum": 0, "interface_npm_sum": 0, "class_methods": 0, "interface_methods": 0, "class_coa": 0.0, "interface_coa": 0.0, "total": 0, "total_methods": 0, "coa": 0.0},
                               "npa": {"class_npa_sum": 0, "interface_npa_sum": 0, "class_attributes": 0, "interface_attributes": 0, "class_cda": 0.0, "interface_cda": 0.0, "total": 0, "total_attributes": 0, "cda": 0.0}},
                   "name": "test.py",
                   "spaces": []}
    });

    assert_eq!(res, expected);
}

// Regression for #540: the `/metrics` `language` field must report the
// canonical lowercase slug — a valid `LANG::from_str` lookup token —
// not a human-pretty display form. Before the fix a `.cpp` file
// surfaced `"c/c++"` and a `.cs` file `"c#"`, neither of which a client
// could feed back through the language vocabulary. `parse::<LANG>()`
// here proves the reported value round-trips.
#[actix_rt::test]
async fn test_web_metrics_language_is_canonical_slug() {
    use big_code_analysis::LANG;

    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/metrics")
                .guard(guard::Header("content-type", "application/json"))
                .route(web::post().to(metrics_json)),
        ),
    )
    .await;

    for (file_name, code, expected_slug, expected_lang) in [
        ("a.cpp", "int x = 1;", "cpp", LANG::Cpp),
        ("a.cs", "class C { int x; }", "csharp", LANG::Csharp),
    ] {
        let req = test::TestRequest::post()
            .uri("/metrics")
            .set_json(WebMetricsPayload {
                id: "lang".to_string(),
                file_name: file_name.to_string(),
                code: code.to_string(),
                scope: Scope::Full,
            })
            .to_request();
        let res: Value = test::call_and_read_body_json(&app, req).await;
        assert_eq!(
            res["language"],
            json!(expected_slug),
            "{file_name} should report the canonical slug",
        );
        assert_eq!(
            expected_slug.parse::<LANG>(),
            Ok(expected_lang),
            "reported language `{expected_slug}` must round-trip via FromStr",
        );
    }
}

#[actix_rt::test]
async fn test_web_metrics_plain() {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/metrics")
                .guard(guard::Header("content-type", "application/octet-stream"))
                .route(web::post().to(metrics_plain)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/metrics?file_name=test.py")
        .insert_header(ContentType::octet_stream())
        .set_payload("def foo():\n    pass\n")
        .to_request();

    let res: Value = test::call_and_read_body_json(&app, req).await;
    // Default scope (`full`) returns the nested tree under the `root`
    // envelope key (#638).
    let expected = json!({
        "id": "",
        "language": "python",
        "root": {"kind": "unit",
                   "start_line": 1,
                   "end_line": 2,
                   "metrics": {"cyclomatic": {"sum": 2, "value": 1, "average": 1.0, "min": 1,"max": 1, "modified": {"sum": 2, "value": 1, "average": 1.0, "min": 1,"max": 1}},
                               "cognitive": {"sum": 0, "value": 0, "average": 0.0 , "min":0, "max":0},
                               "nargs": {"function_args": 0, "function_args_average": 0.0, "closure_args": 0, "closure_args_average": 0.0, "total": 0, "value": 0, "average": 0.0, "closure_args_max": 0, "closure_args_min": 0, "function_args_max": 0, "function_args_min": 0},
                               "nexits": {"sum": 0, "average": 0.0,"min":0,"max":0},
                               "halstead": {"bugs": 0.002_712_967_490_108_627,
                                            "difficulty": 2.0,
                                            "effort": 23.219_280_948_873_62,
                                            "length": 5,
                                            "estimated_program_length": 8.0,
                                            "purity_ratio": 1.6,
                                            "level": 0.5,
                                            "total_operands": 1,
                                            "total_operators": 4,
                                            "vocabulary": 5,
                                            "time": 1.289_960_052_715_201,
                                            "unique_operands": 1,
                                            "unique_operators": 4,
                                            "volume": 11.609_640_474_436_81},
                               "loc": {"cloc": 0, "ploc": 2, "lloc": 1, "sloc": 2, "blank": 0, "cloc_average": 0.0, "ploc_average": 1.0, "lloc_average": 0.5, "sloc_average": 1.0, "blank_average": 0.0, "cloc_min": 0, "ploc_min": 2, "lloc_min": 1, "sloc_min": 2, "blank_min": 0, "cloc_max": 0, "ploc_max": 2, "lloc_max": 1, "sloc_max": 2, "blank_max": 0, "dloc": 0, "dloc_average": 0.0, "dloc_min": 0, "dloc_max": 0},
                               "nom": {"functions": 1, "closures": 0, "functions_average": 0.5, "closures_average": 0.0, "total": 1, "average": 0.5, "closures_min": 0, "closures_max": 0, "functions_min": 0, "functions_max": 1},
                               "tokens": {"tokens": 6, "average": 3.0, "min": 0, "max": 6},
                               "mi": {"original": 146.561_469_367_545_93,
                                      "sei": 146.561_469_367_545_93,
                                      "visual_studio": 85.708_461_618_447_91},
                               "abc": {"assignments": 0, "branches": 0, "conditions": 0, "magnitude": 0.0, "value": 0.0, "assignments_average": 0.0, "branches_average": 0.0, "conditions_average": 0.0, "assignments_min": 0, "assignments_max": 0, "branches_min": 0, "branches_max": 0, "conditions_min": 0, "conditions_max": 0},
                               "wmc": {"class_wmc_sum": 0, "interface_wmc_sum": 0, "total": 0},
                               "npm": {"class_npm_sum": 0, "interface_npm_sum": 0, "class_methods": 0, "interface_methods": 0, "class_coa": 0.0, "interface_coa": 0.0, "total": 0, "total_methods": 0, "coa": 0.0},
                               "npa": {"class_npa_sum": 0, "interface_npa_sum": 0, "class_attributes": 0, "interface_attributes": 0, "class_cda": 0.0, "interface_cda": 0.0, "total": 0, "total_attributes": 0, "cda": 0.0}},
                   "name": "test.py",
                   "spaces": [{"kind": "function",
                               "start_line": 1,
                               "end_line": 2,
                               "metrics": {"cyclomatic": {"sum": 1, "value": 1, "average": 1.0, "min": 1,"max": 1, "modified": {"sum": 1, "value": 1, "average": 1.0, "min": 1,"max": 1}},
                                           "cognitive": {"sum": 0, "value": 0, "average": 0.0 , "min":0, "max":0},
                                           "nargs": {"function_args": 0, "function_args_average": 0.0, "closure_args": 0, "closure_args_average": 0.0, "total": 0, "value": 0, "average": 0.0, "closure_args_max": 0, "closure_args_min": 0, "function_args_max": 0, "function_args_min": 0},
                                           "nexits": {"sum": 0, "average": 0.0,"min":0,"max":0},
                                           "halstead": {"bugs": 0.002_712_967_490_108_627,
                                                        "difficulty": 2.0,
                                                        "effort": 23.219_280_948_873_62,
                                                        "length": 5,
                                                        "estimated_program_length": 8.0,
                                                        "purity_ratio": 1.6,
                                                        "level": 0.5,
                                                        "total_operands": 1,
                                                        "total_operators": 4,
                                                        "vocabulary": 5,
                                                        "time": 1.289_960_052_715_201,
                                                        "unique_operands": 1,
                                                        "unique_operators": 4,
                                                        "volume": 11.609_640_474_436_81},
                                           "loc": {"cloc": 0, "ploc": 2, "lloc": 1, "sloc": 2, "blank": 0, "cloc_average": 0.0, "ploc_average": 2.0, "lloc_average": 1.0, "sloc_average": 2.0, "blank_average": 0.0, "cloc_min": 0, "ploc_min": 2, "lloc_min": 1, "sloc_min": 2, "blank_min": 0, "cloc_max": 0, "ploc_max": 2, "lloc_max": 1, "sloc_max": 2, "blank_max": 0, "dloc": 0, "dloc_average": 0.0, "dloc_min": 0, "dloc_max": 0},
                                           "nom": {"functions": 1, "closures": 0, "functions_average": 1.0, "closures_average": 0.0, "total": 1, "average": 1.0, "closures_min": 0, "closures_max": 0, "functions_min": 1, "functions_max": 1},
                                           "tokens": {"tokens": 6, "average": 6.0, "min": 6, "max": 6},
                                           "mi": {"original": 146.791_469_367_545_94,
                                                  "sei": 146.791_469_367_545_94,
                                                  "visual_studio": 85.842_964_542_424_53},
                                           "abc": {"assignments": 0, "branches": 0, "conditions": 0, "magnitude": 0.0, "value": 0.0, "assignments_average": 0.0, "branches_average": 0.0, "conditions_average": 0.0, "assignments_min": 0, "assignments_max": 0, "branches_min": 0, "branches_max": 0, "conditions_min": 0, "conditions_max": 0}},
                               "name": "foo",
                               "spaces": []}]}
    });

    assert_eq!(res, expected);
}

/// Guard-rejection regression: the production `/metrics` plain route
/// requires `application/octet-stream`. A `text/plain` request must
/// fall through to 404 instead of being routed to `metrics_plain`.
/// See issue #294.
#[actix_rt::test]
async fn test_web_metrics_plain_rejects_text_plain() {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/metrics")
                .guard(guard::Header("content-type", "application/octet-stream"))
                .route(web::post().to(metrics_plain)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/metrics?file_name=test.py")
        .insert_header(ContentType::plaintext())
        .set_payload("def foo():\n    pass\n")
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[actix_rt::test]
async fn test_web_function_json() {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/function")
                .guard(guard::Header("content-type", "application/json"))
                .route(web::post().to(function_json)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/function")
        .set_json(WebFunctionPayload {
            id: "1234".to_string(),
            file_name: "test.py".to_string(),
            code: "def foo():\n    pass\n\ndef bar():\n    pass".to_string(),
        })
        .to_request();

    let res: Value = test::call_and_read_body_json(&app, req).await;
    let expected = json!({
        "id": "1234",
        "language": "python",
        "spans": [
            {
                "end_line": 2,
                "name": "foo",
                "start_line": 1
            },
            {
                "end_line": 5,
                "name": "bar",
                "start_line": 4
            }
        ]
    });

    assert_eq!(res, expected);
}

#[actix_rt::test]
async fn test_web_function_plain() {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/function")
                .guard(guard::Header("content-type", "application/octet-stream"))
                .route(web::post().to(function_plain)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/function?file_name=test.py")
        .insert_header(ContentType::octet_stream())
        .set_payload("def foo():\n    pass\n\ndef bar():\n    pass")
        .to_request();

    let res: Value = test::call_and_read_body_json(&app, req).await;
    let expected = json!({
        "id": "",
        "language": "python",
        "spans": [
            {
                "end_line": 2,
                "name": "foo",
                "start_line": 1
            },
            {
                "end_line": 5,
                "name": "bar",
                "start_line": 4
            }
        ]
    });

    assert_eq!(res, expected);
}

/// Guard-rejection regression: the production `/function` plain route
/// requires `application/octet-stream`. A `text/plain` request must
/// fall through to 404 instead of being routed to `function_plain`.
/// See issue #294.
#[actix_rt::test]
async fn test_web_function_plain_rejects_text_plain() {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/function")
                .guard(guard::Header("content-type", "application/octet-stream"))
                .route(web::post().to(function_plain)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/function?file_name=test.py")
        .insert_header(ContentType::plaintext())
        .set_payload("def foo():\n    pass\n\ndef bar():\n    pass")
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[traced_test]
#[actix_rt::test]
async fn test_run_parse_error_does_not_leak_internals() {
    let config = test_config();
    let result = run_parse(&config, "req-leak-json", || -> String {
        panic!("secret internal detail")
    })
    .await;
    assert_error_sanitized(result).await;
    // The server-side log must carry the correlation id, the failure
    // marker, and the underlying panic detail for ops diagnostics — even
    // though `assert_error_sanitized` already proved that same detail is
    // scrubbed from the HTTP body. Asserting the detail's presence in the
    // log and absence from the body on the same string pins the contract.
    assert!(logs_contain("Parse task failed"));
    assert!(logs_contain("req-leak-json"));
    assert!(logs_contain("secret internal detail"));
}

#[traced_test]
#[actix_rt::test]
async fn test_run_parse_error_with_timeout_does_not_leak_internals() {
    let config = test_config_with_timeout(Duration::from_secs(5));
    let result = run_parse(&config, "req-leak-timeout", || -> String {
        panic!("secret internal detail")
    })
    .await;
    assert_error_sanitized(result).await;
    assert!(logs_contain("Parse task failed"));
    assert!(logs_contain("req-leak-timeout"));
    assert!(logs_contain("secret internal detail"));
}

#[traced_test]
#[actix_rt::test]
async fn test_run_parse_timeout_returns_504() {
    let config = test_config_with_timeout(Duration::from_millis(50));
    // The blocking task outlives the timeout, but exits shortly after to keep
    // the test fast (the cleanup task awaits the JoinHandle).
    let result = run_parse(&config, "req-timeout", || {
        std::thread::sleep(Duration::from_millis(200));
        "completed"
    })
    .await;

    let err = result.unwrap_err();
    let resp = err.error_response();
    assert_eq!(resp.status(), StatusCode::GATEWAY_TIMEOUT);
    // The 504 now carries the uniform `{error, id}` JSON body (#639); the
    // `id` echoes the correlation id passed to `run_parse`.
    assert_eq!(
        resp.headers().get(http::header::CONTENT_TYPE).unwrap(),
        "application/json"
    );
    let body = actix_web::body::to_bytes(resp.into_body()).await.unwrap();
    let parsed: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(parsed["error"], json!(PARSE_TIMEOUT));
    assert_eq!(parsed["id"], json!("req-timeout"));
    // The timeout must be logged server-side, correlated to the request id.
    assert!(logs_contain("Parse timed out"));
    assert!(logs_contain("req-timeout"));
}

#[actix_rt::test]
async fn test_run_parse_timeout_increments_orphan_counter_and_decrements_on_completion() {
    let orphaned = Arc::new(AtomicUsize::new(0));
    // Use a channel so the blocking task exits quickly after the timeout fires.
    let (tx, rx) = std::sync::mpsc::channel::<()>();

    let config = web::Data::new(ParseConfig {
        timeout: Some(Duration::from_millis(50)),
        semaphore: Arc::new(Semaphore::new(4)),
        orphaned_tasks: Arc::clone(&orphaned),
        max_orphaned_tasks: 64,
        max_body_size: TEST_MAX_BODY_SIZE,
    });

    let err = run_parse(&config, "req-orphan", move || {
        // Block until the test signals completion.
        let _ = rx.recv();
    })
    .await
    .unwrap_err();
    assert_eq!(err.error_response().status(), StatusCode::GATEWAY_TIMEOUT);

    // Counter must be 1 immediately after timeout.
    assert_eq!(orphaned.load(Ordering::Acquire), 1);

    // Unblock the orphaned task so it can finish.
    let _ = tx.send(());

    // Poll until the cleanup task has decremented the counter.
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(10)).await;
        if orphaned.load(Ordering::Acquire) == 0 {
            break;
        }
    }
    assert_eq!(orphaned.load(Ordering::Acquire), 0);
}

/// How long a test waits for an event it has already caused: a task
/// starting, a permit returning, a result arriving. It guards against a
/// hang; no assertion depends on an event being quick.
const LIVE_BOUND: Duration = Duration::from_secs(10);

/// Lines of the source [`parse_is_cancelled`] parses, enough parse
/// operations for the runtime to call the cancellation callback.
const PROBE_LINES: usize = 2_000;

/// Whether a parse on this thread is cancelled. A cancelled parse yields
/// the empty tree, which ends at byte 0; one that runs yields its input.
fn parse_is_cancelled() -> bool {
    let code = "fn f() {}\n".repeat(PROBE_LINES);
    let ast = big_code_analysis::Ast::parse(big_code_analysis::Source::new(
        big_code_analysis::LANG::Rust,
        code.as_bytes(),
    ))
    .expect("the rust feature is enabled");
    ast.root_node().end_byte() == 0
}

/// The probe the tests below stand on tells a cancelled parse from one
/// that runs.
#[actix_rt::test]
async fn test_parse_is_cancelled_tells_cancelled_from_running() {
    assert!(
        !parse_is_cancelled(),
        "an uncancelled parse reads its input"
    );
    let cancel = big_code_analysis::ParseCancel::new();
    cancel.cancel();
    assert!(
        cancel.run(parse_is_cancelled),
        "a parse under a cancelled scope yields the empty tree"
    );
}

/// The blocking half of a task a test holds in flight: it reports that it
/// started, waits for the test to release it, then reports whether its
/// parse is cancelled. Nothing in it depends on how long a parse takes.
struct HeldTask {
    started: tokio::sync::mpsc::UnboundedSender<()>,
    release: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
    outcome: tokio::sync::mpsc::UnboundedSender<bool>,
}

impl HeldTask {
    fn run(&self) {
        let _ = self.started.send(());
        // A test that panics drops its sender, which releases the task too.
        let _ = self
            .release
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .recv();
        // The server sets the flag as its handler or deadline ends, which
        // may follow what released the task, such as the return of a
        // permit, so look again until it reads as set.
        let give_up = std::time::Instant::now() + LIVE_BOUND;
        let cancelled = loop {
            if parse_is_cancelled() {
                break true;
            }
            if std::time::Instant::now() >= give_up {
                break false;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let _ = self.outcome.send(cancelled);
    }
}

/// The test's half of a [`HeldTask`].
struct Hold {
    started: tokio::sync::mpsc::UnboundedReceiver<()>,
    release: std::sync::mpsc::Sender<()>,
    outcome: tokio::sync::mpsc::UnboundedReceiver<bool>,
}

impl Hold {
    fn new() -> (Self, Arc<HeldTask>) {
        let (started_tx, started) = tokio::sync::mpsc::unbounded_channel();
        let (release, release_rx) = std::sync::mpsc::channel();
        let (outcome_tx, outcome) = tokio::sync::mpsc::unbounded_channel();
        let task = Arc::new(HeldTask {
            started: started_tx,
            release: std::sync::Mutex::new(release_rx),
            outcome: outcome_tx,
        });
        (
            Self {
                started,
                release,
                outcome,
            },
            task,
        )
    }

    /// Returns once the task runs on the blocking pool.
    async fn started(&mut self) {
        tokio::time::timeout(LIVE_BOUND, self.started.recv())
            .await
            .expect("the task must start within the bound")
            .expect("the task reports that it started");
    }

    /// Lets the task go on and says whether its parse was cancelled.
    async fn release(&mut self) -> bool {
        self.release
            .send(())
            .expect("the held task is still waiting");
        // Past the task's own bound, so a parse that never reads as
        // cancelled fails the caller's assertion rather than this wait.
        tokio::time::timeout(LIVE_BOUND * 2, self.outcome.recv())
            .await
            .expect("the released task must report within the bound")
            .expect("the task reports its outcome")
    }
}

/// A timed-out request's parse is asked to stop, so its orphan ends soon
/// after the deadline rather than whenever the parse would have finished
/// (#1939). The task is held until the deadline has passed and the request
/// has failed, so only a cancellation made by `run_parse` can show in its
/// parse. expected: the orphan counts once while held, then its parse
/// reads as cancelled and the count returns to zero.
#[actix_rt::test]
async fn test_run_parse_timeout_stops_the_orphaned_parse() {
    let orphaned = Arc::new(AtomicUsize::new(0));
    let config = web::Data::new(ParseConfig {
        timeout: Some(Duration::from_millis(50)),
        semaphore: Arc::new(Semaphore::new(4)),
        orphaned_tasks: Arc::clone(&orphaned),
        max_orphaned_tasks: 64,
        max_body_size: TEST_MAX_BODY_SIZE,
    });
    let (mut hold, task) = Hold::new();
    let err = run_parse(&config, "req-stop", move || task.run())
        .await
        .unwrap_err();
    assert_eq!(err.error_response().status(), StatusCode::GATEWAY_TIMEOUT);
    hold.started().await;
    assert_eq!(orphaned.load(Ordering::Acquire), 1);

    assert!(
        hold.release().await,
        "the orphaned parse must have been cancelled"
    );
    let started = std::time::Instant::now();
    while orphaned.load(Ordering::Acquire) != 0 && started.elapsed() < LIVE_BOUND {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(
        orphaned.load(Ordering::Acquire),
        0,
        "the cancelled orphan must end within {LIVE_BOUND:?}"
    );
}

/// A `run_parse` future dropped before its deadline cancels its parse, as
/// a timed-out one does (#1939). This drops the future by hand and says
/// nothing about sockets: which disconnects make actix drop a handler is
/// what `test_live_server_reset_drops_the_handler` and
/// `test_live_server_half_closed_client_gets_its_response` show. No
/// timeout is configured, so only the drop can stop the parse. expected:
/// the parse reads as cancelled; without the guard nothing sets the flag.
#[actix_rt::test]
async fn test_run_parse_dropped_future_stops_its_parse() {
    use futures::future::{Either, select};

    let config = web::Data::new(ParseConfig {
        timeout: None,
        semaphore: Arc::new(Semaphore::new(4)),
        orphaned_tasks: Arc::new(AtomicUsize::new(0)),
        max_orphaned_tasks: 64,
        max_body_size: TEST_MAX_BODY_SIZE,
    });
    let (mut hold, task) = Hold::new();
    let request = Box::pin(run_parse(&config, "req-dropped", move || task.run()));
    let started = Box::pin(hold.started());
    match select(request, started).await {
        Either::Left(_) => panic!("the held request must still be running"),
        Either::Right(((), request)) => drop(request),
    }
    assert!(
        hold.release().await,
        "the dropped future's parse must have been cancelled"
    );
}

/// A `bca-web` server on an ephemeral loopback port, built by the
/// production [`serve`]: its middleware, routes and HTTP settings, HTTP/1
/// half-close included, on a socket the test binds itself and without OS
/// signal handling. Besides the production routes it has `POST /held`,
/// which runs a [`HeldTask`] through `run_parse` as the handlers do. It
/// has one parse permit the test watches: a request's handler holds it
/// from admission until the handler returns or is dropped. Dropping this
/// asks the server to stop.
struct LiveServer {
    addr: std::net::SocketAddr,
    permits: Arc<Semaphore>,
    hold: Hold,
    handle: actix_web::dev::ServerHandle,
}

impl LiveServer {
    fn start(deadline: Duration) -> Self {
        let listener =
            std::net::TcpListener::bind("127.0.0.1:0").expect("bind an ephemeral loopback port");
        let addr = listener
            .local_addr()
            .expect("a bound listener has an address");
        let permits = Arc::new(Semaphore::new(1));
        let config = web::Data::new(ParseConfig {
            timeout: Some(deadline),
            semaphore: Arc::clone(&permits),
            orphaned_tasks: Arc::new(AtomicUsize::new(0)),
            max_orphaned_tasks: 64,
            max_body_size: TEST_MAX_BODY_SIZE,
        });
        let (hold, task) = Hold::new();
        let routes = move |cfg: &mut web::ServiceConfig| {
            configure_routes(cfg);
            let task = Arc::clone(&task);
            cfg.route(
                "/held",
                web::post().to(move |config: web::Data<ParseConfig>| {
                    let task = Arc::clone(&task);
                    async move {
                        run_parse(&config, "held", move || task.run())
                            .await
                            .map(|()| HttpResponse::Ok().finish())
                    }
                }),
            );
        };
        let server = serve(
            Listen::Socket(listener),
            1,
            config,
            CorsPolicy::Disabled,
            routes,
        )
        .expect("the test server starts");
        let handle = server.handle();
        actix_rt::spawn(server);
        Self {
            addr,
            permits,
            hold,
            handle,
        }
    }

    /// Sends a whole `POST /held` and returns once its task runs, so the
    /// request was admitted, holds the permit and has its parse spawned
    /// before the caller disconnects.
    async fn send_held_request(&mut self) -> tokio::net::TcpStream {
        use tokio::io::AsyncWriteExt as _;

        let request = format!(
            "POST /held HTTP/1.1\r\nHost: {}\r\nContent-Length: 0\r\n\r\n",
            self.addr
        );
        let mut stream = tokio::net::TcpStream::connect(self.addr)
            .await
            .expect("connect to the test server");
        stream
            .write_all(request.as_bytes())
            .await
            .expect("send the request");
        self.hold.started().await;
        assert_eq!(
            self.permits.available_permits(),
            0,
            "a running request holds the permit"
        );
        stream
    }

    async fn stop(self) {
        self.handle.stop(false).await;
    }
}

impl Drop for LiveServer {
    fn drop(&mut self) {
        // `stop` sends its command before it returns the future, so a test
        // that panics before its own `stop` still asks the server to end.
        drop(self.handle.stop(false));
    }
}

/// A connection reset before the client closes its sending side drops
/// its handler, which returns the parse permit and cancels its parse
/// through `CancelOnDrop`. The task is held and the deadline is far off,
/// so only the reset can end the handler. expected: the permit comes
/// back within the bound and the parse then reads as cancelled. An
/// ordinary close in place of the reset keeps the handler until its
/// deadline and fails.
#[actix_rt::test]
async fn test_live_server_reset_drops_the_handler() {
    // Far past `LIVE_BOUND`, so the deadline cannot be what ends it.
    const DEADLINE: Duration = Duration::from_secs(60);

    let mut server = LiveServer::start(DEADLINE);
    let stream = server.send_held_request().await;
    stream
        .set_zero_linger()
        .expect("SO_LINGER 0 makes the close a reset");
    drop(stream);
    let permit = tokio::time::timeout(LIVE_BOUND, Arc::clone(&server.permits).acquire_owned())
        .await
        .expect("a reset connection must drop its handler within the bound")
        .expect("the semaphore stays open");
    drop(permit);
    assert!(
        server.hold.release().await,
        "a dropped handler must cancel its parse"
    );
    server.stop().await;
}

/// HTTP/1 lets a client close its sending side (FIN) once its request is
/// out and still read the response, so a FIN does not end the handler:
/// it runs to its deadline, whose `504` the half-closed client receives,
/// and only then does `CancelOnDrop` stop the parse. A client that closes
/// both sides sends the same FIN, so its request also runs to the
/// deadline. The task is held, so the deadline is what ends it.
/// expected: a `504` response, read after the FIN, and then a parse that
/// reads as cancelled.
#[actix_rt::test]
async fn test_live_server_half_closed_client_gets_its_response() {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    // Short, since the handler runs until it.
    const DEADLINE: Duration = Duration::from_secs(2);

    let mut server = LiveServer::start(DEADLINE);
    let mut stream = server.send_held_request().await;
    stream.shutdown().await.expect("half-close the connection");
    let mut response = Vec::new();
    tokio::time::timeout(LIVE_BOUND, stream.read_to_end(&mut response))
        .await
        .expect("the response must arrive within the bound")
        .expect("read the response");
    let response = String::from_utf8_lossy(&response);
    assert!(
        response.starts_with("HTTP/1.1 504"),
        "a half-closed client must get the deadline's 504, got: {response}"
    );
    assert!(
        server.hold.release().await,
        "a request that ended at its deadline must cancel its parse"
    );
    server.stop().await;
}

/// A timed-out request's AST export stops as its parse does. An unclosed
/// nested Tcl `expr` parses at once but recovers into one `ERROR` node
/// whose every child's field is read, which is quadratic in the nesting
/// (#1942), so the export, not the parse, outlives the deadline.
/// expected: the parse finished whole, and the export, cancelled at the
/// deadline, yields no tree well inside the bound; the uncancelled export
/// ran for 24 s in a debug build.
#[actix_rt::test]
async fn test_run_parse_timeout_stops_the_orphaned_export() {
    // Parentheses of the unclosed `expr`, far more than export inside the
    // bound below.
    const DEPTH: usize = 100_000;
    // How long the orphaned export may outlive the deadline.
    const ORPHAN_BOUND: Duration = Duration::from_secs(10);

    let config = web::Data::new(ParseConfig {
        timeout: Some(Duration::from_millis(500)),
        semaphore: Arc::new(Semaphore::new(4)),
        orphaned_tasks: Arc::new(AtomicUsize::new(0)),
        max_orphaned_tasks: 64,
        max_body_size: TEST_MAX_BODY_SIZE,
    });
    let code = format!("expr {{{}1{}\n", "(".repeat(DEPTH), ")".repeat(DEPTH));
    let (exported, export_end) = std::sync::mpsc::channel::<(bool, bool)>();
    let err = run_parse(&config, "req-export", move || {
        let ast = big_code_analysis::Ast::parse(big_code_analysis::Source::new(
            big_code_analysis::LANG::Tcl,
            code.as_bytes(),
        ))
        .expect("the tcl feature is enabled");
        // A cancelled parse yields the empty tree, which ends at byte 0.
        let parsed = ast.root_node().end_byte() != 0;
        let tree = ast.dump(AstCfg {
            id: String::new(),
            language: String::new(),
            comment: false,
            span: false,
        });
        let _ = exported.send((parsed, tree.root.is_none()));
    })
    .await
    .unwrap_err();
    assert_eq!(err.error_response().status(), StatusCode::GATEWAY_TIMEOUT);

    let (parsed, cancelled) =
        tokio::task::spawn_blocking(move || export_end.recv_timeout(ORPHAN_BOUND))
            .await
            .expect("the waiting task must not panic")
            .expect("the orphaned export must stop within the bound");
    assert!(parsed, "the parse must finish inside the deadline");
    assert!(cancelled, "the orphaned export must have been cancelled");
}

#[actix_rt::test]
async fn test_run_parse_rejects_with_503_when_orphan_threshold_exceeded() {
    // Pre-fill the counter to the threshold.
    let orphaned = Arc::new(AtomicUsize::new(10));
    let config = web::Data::new(ParseConfig {
        timeout: Some(Duration::from_secs(5)),
        semaphore: Arc::new(Semaphore::new(4)),
        orphaned_tasks: Arc::clone(&orphaned),
        max_orphaned_tasks: 10,
        max_body_size: TEST_MAX_BODY_SIZE,
    });

    // The closure should never run because the threshold check fires first.
    let result = run_parse(&config, "req-503", || "should not run").await;
    let err = result.unwrap_err();
    let resp = err.error_response();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    // 503 now carries the uniform `{error, id}` JSON body (#639).
    let body = actix_web::body::to_bytes(resp.into_body()).await.unwrap();
    let parsed: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(parsed["error"], json!("parse pool saturated"));
    assert_eq!(parsed["id"], json!("req-503"));
}

#[actix_rt::test]
async fn test_run_parse_rechecks_orphan_cap_after_semaphore_admission() {
    use std::sync::atomic::AtomicBool;

    // Regression test for #291: a burst that passes the pre-admission
    // check while the orphan counter is still low must be rejected by
    // the post-admission re-check rather than spawning additional
    // blocking work.
    //
    // The semaphore has a single permit so admissions are serialised.
    // The counter is initialised one below the cap, so the
    // pre-admission check passes; the test holds the permit, bumps the
    // counter past the cap while the queued request waits, then
    // releases the permit and expects rejection without the closure
    // running.
    let orphaned = Arc::new(AtomicUsize::new(9));
    let config = web::Data::new(ParseConfig {
        timeout: None,
        semaphore: Arc::new(Semaphore::new(1)),
        orphaned_tasks: Arc::clone(&orphaned),
        max_orphaned_tasks: 10,
        max_body_size: TEST_MAX_BODY_SIZE,
    });

    // Hold the single semaphore permit so the second request must queue.
    let held_permit = Arc::clone(&config.semaphore).acquire_owned().await.unwrap();

    // Drive the would-be request from a LocalSet because actix_web::Error
    // is `!Send`, so it cannot cross a `tokio::spawn` boundary. The
    // LocalSet's `spawn_local` keeps the future on the current thread.
    let local = tokio::task::LocalSet::new();
    let closure_ran = Arc::new(AtomicBool::new(false));
    let closure_ran_for_task = Arc::clone(&closure_ran);

    let outcome = local
        .run_until(async {
            let config_for_task = config.clone();
            let queued = tokio::task::spawn_local(async move {
                run_parse(&config_for_task, "req-recheck", move || {
                    closure_ran_for_task.store(true, Ordering::Release);
                    "should not run"
                })
                .await
            });

            // Give the queued task a chance to reach the semaphore wait.
            tokio::time::sleep(Duration::from_millis(50)).await;

            // Simulate another request orphaning a blocking task in
            // the meantime, pushing the counter up to the cap.
            orphaned.fetch_add(1, Ordering::Release);

            // Release the permit so the queued request is admitted.
            drop(held_permit);

            queued.await.unwrap()
        })
        .await;

    let err = outcome.unwrap_err();
    let resp = err.error_response();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    // 503 now carries the uniform `{error, id}` JSON body (#639).
    let body = actix_web::body::to_bytes(resp.into_body()).await.unwrap();
    let parsed: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(parsed["error"], json!("parse pool saturated"));
    assert_eq!(parsed["id"], json!("req-recheck"));
    assert!(
        !closure_ran.load(Ordering::Acquire),
        "closure must not run when orphan cap is exceeded post-admission",
    );

    // The dropped permit must be returned to the pool for subsequent requests.
    assert_eq!(config.semaphore.available_permits(), 1);
}

// Regression test for #336: the global `JsonConfig` registered on
// the `App` is what bounds JSON payload size. The four per-route
// `.app_data(web::Json::<T>)` calls removed in this change were
// function-item values, not `JsonConfig` instances, and the
// `Json<T>` extractor only honors `JsonConfig::from_req`. Build a
// service with a small global limit and assert that a body
// exceeding it is rejected with 413.
//
// The resource is wired with the same `guard::Header` filter the
// production `/ast` route uses (server.rs:411) so the test
// exercises the exact dispatch shape whose `.app_data` line was
// deleted — guard precedence vs. payload-size enforcement is then
// covered by this assertion rather than left implicit. `set_json`
// sets the `Content-Type: application/json` header on the request,
// so the request matches the guard.
#[actix_rt::test]
async fn test_web_json_payload_too_large() {
    // Use a tiny limit so the test does not allocate megabytes.
    const TEST_JSON_LIMIT: usize = 256;

    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .app_data(web::JsonConfig::default().limit(TEST_JSON_LIMIT))
            .service(
                web::resource("/ast")
                    .guard(guard::Header("content-type", "application/json"))
                    .route(web::post().to(ast_parser)),
            ),
    )
    .await;

    // Construct a JSON body whose serialized form exceeds the limit
    // by padding the `code` field. The full payload (including
    // surrounding JSON structure) is well over TEST_JSON_LIMIT bytes.
    let oversized_code = "a".repeat(TEST_JSON_LIMIT * 2);
    let req = test::TestRequest::post()
        .uri("/ast")
        .set_json(AstPayload {
            id: "1234".to_string(),
            file_name: "foo.c".to_string(),
            code: oversized_code,
            comment: false,
            span: true,
        })
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

// The octet-stream handlers read the body with the raw `web::Payload`
// extractor, which ignores `web::PayloadConfig`. Before this fix the
// previously-attached `PayloadConfig` was dead config and the body was
// accumulated with no size limit (issue #426: unbounded-body OOM DoS).
// `get_code` now enforces `ParseConfig::max_body_size` incrementally and
// returns 413 once the running total would exceed it.
//
// Small limit so the oversized body is a handful of bytes, not megabytes.
const TEST_OCTET_LIMIT: usize = 16;

/// Builds an app routing `/{path}` (octet-stream) to `handler` with a tiny
/// body limit, then asserts an oversized body is rejected with 413.
macro_rules! assert_plain_payload_too_large {
    ($name:ident, $path:literal, $handler:ident) => {
        #[actix_rt::test]
        async fn $name() {
            let app = test::init_service(
                App::new()
                    .app_data(test_config_with_body_limit(TEST_OCTET_LIMIT))
                    .service(
                        web::resource($path)
                            .guard(guard::Header("content-type", "application/octet-stream"))
                            .route(web::post().to($handler)),
                    ),
            )
            .await;

            // One byte over the limit must be rejected.
            let oversized = "a".repeat(TEST_OCTET_LIMIT + 1);
            let req = test::TestRequest::post()
                .uri(concat!($path, "?file_name=foo.c"))
                .insert_header(ContentType::octet_stream())
                .set_payload(oversized)
                .to_request();

            let resp = test::call_service(&app, req).await;
            assert_eq!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
        }
    };
}

assert_plain_payload_too_large!(
    test_web_comment_plain_payload_too_large,
    "/comment",
    comment_removal_plain
);
assert_plain_payload_too_large!(
    test_web_metrics_plain_payload_too_large,
    "/metrics",
    metrics_plain
);
assert_plain_payload_too_large!(
    test_web_function_plain_payload_too_large,
    "/function",
    function_plain
);

// A body whose length is exactly at the limit must still be accepted (not
// rejected with 413): the incremental check rejects only when the running
// total *exceeds* `max_body_size`. `int x;//c` is 9 bytes, within the
// 16-byte limit, and carries a comment so the handler emits stripped code
// (200) rather than 204 No Content.
#[actix_rt::test]
async fn test_web_comment_plain_at_limit_succeeds() {
    const BODY: &str = "int x;//c";
    assert!(BODY.len() <= TEST_OCTET_LIMIT);

    let app = test::init_service(
        App::new()
            .app_data(test_config_with_body_limit(TEST_OCTET_LIMIT))
            .service(
                web::resource("/comment")
                    .guard(guard::Header("content-type", "application/octet-stream"))
                    .route(web::post().to(comment_removal_plain)),
            ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/comment?file_name=foo.c")
        .insert_header(ContentType::octet_stream())
        .set_payload(BODY)
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
}

// --- Content-Type guard interop (#515) ---------------------------------
//
// These tests build the app via the production `configure_routes` so they
// exercise the real `fn_guard` content-type matching and the diagnostic
// `default_service`, not a per-test inline route. A raw `Content-Type`
// header string is set explicitly (rather than `ContentType::json()`) so
// the guard sees exactly the bytes a real client would send.

/// A minimal C AST request body, reused across the guard tests.
fn ast_request_body() -> serde_json::Value {
    json!({
        "id": "ct-515",
        "file_name": "foo.c",
        "code": "int x = 1;",
        "comment": false,
        "span": true
    })
}

#[actix_rt::test]
async fn test_web_ast_accepts_json_charset_suffix() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    // The exact variant browsers / Python `requests` send and that the
    // old exact-match `guard::Header` rejected with a bodyless 404.
    let req = test::TestRequest::post()
        .uri("/v1/ast")
        .insert_header(("content-type", "application/json; charset=utf-8"))
        .set_payload(ast_request_body().to_string())
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body = test::read_body(resp).await;
    let parsed: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(parsed["id"], json!("ct-515"));
    assert_eq!(parsed["root"]["type"], json!("translation_unit"));
}

/// Kotlin whose last line holds an annotation, sent with no final newline,
/// once spun the pinned grammar's scanner forever. Past the deadline the
/// request got `504`, its orphan never ended, and enough of them made every
/// endpoint answer `503`. expected: `200`, because the parser appends the
/// `\n` both scanner loops stop at. The server runs on a thread of its
/// own: a runtime waits for its blocking tasks when it shuts down, so a test
/// on the runtime that holds a parse that never ends hangs instead of
/// failing.
#[core::prelude::v1::test]
fn test_web_ast_kotlin_ending_in_an_annotation_line_answers() {
    // How long the server lets a parse run before it answers `504`.
    const PARSE_DEADLINE: Duration = Duration::from_secs(10);
    // Twice the parse deadline, so a regression's `504` arrives and is what
    // the test reports.
    const ANSWER_DEADLINE: Duration = Duration::from_secs(20);
    let codes = ["class C\n@Ann", "val p = 1\n@A(x y"];
    let (sender, answers) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        actix_rt::System::new().block_on(async move {
            let app = test::init_service(
                App::new()
                    .app_data(test_config_with_timeout(PARSE_DEADLINE))
                    .configure(configure_routes),
            )
            .await;
            for code in codes {
                let req = test::TestRequest::post()
                    .uri("/v1/ast")
                    .insert_header(("content-type", "application/json"))
                    .set_payload(
                        json!({
                            "id": "kt",
                            "file_name": "a.kt",
                            "code": code,
                            "comment": false,
                            "span": false
                        })
                        .to_string(),
                    )
                    .to_request();
                let resp = test::call_service(&app, req).await;
                let status = resp.status();
                if sender.send((status, test::read_body(resp).await)).is_err() {
                    return;
                }
            }
        });
    });
    for code in codes {
        let (status, body) = answers
            .recv_timeout(ANSWER_DEADLINE)
            .unwrap_or_else(|error| panic!("{code:?}: the server did not answer: {error}"));
        assert_eq!(status, StatusCode::OK, "{code:?}");
        let parsed: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(parsed["root"]["type"], json!("source_file"), "{code:?}");
    }
}

/// A span as `/v1/ast` renders it: 1-based rows and columns, then bytes.
fn ast_span(start: (u64, u64), end: (u64, u64), bytes: (u64, u64)) -> Value {
    json!({
        "start_line": start.0, "start_col": start.1, "end_line": end.0, "end_col": end.1,
        "start_byte": bytes.0, "end_byte": bytes.1
    })
}

/// A node as `/v1/ast` renders it.
fn ast_node_with(kind: &str, value: &str, span: Value, children: Vec<Value>) -> Value {
    Value::Object(serde_json::Map::from_iter([
        ("type".to_owned(), json!(kind)),
        ("value".to_owned(), json!(value)),
        ("span".to_owned(), span),
        ("field_name".to_owned(), Value::Null),
        ("children".to_owned(), Value::Array(children)),
    ]))
}

/// A leaf node as `/v1/ast` renders it.
fn ast_leaf(kind: &str, value: &str, span: Value) -> Value {
    ast_node_with(kind, value, span, Vec::new())
}

/// A node with children as `/v1/ast` renders it.
fn ast_node(kind: &str, span: Value, children: Vec<Value>) -> Value {
    ast_node_with(kind, "", span, children)
}

/// The Kotlin final newline through every byte-faithful endpoint: `/v1/ast`
/// with spans, and `/v1/comment` as JSON and as an octet stream. Each answers
/// over the bytes the parser read, so where the guard pads, the root and the
/// stripped code end one `\n` after the request's bytes, and where it does
/// not, they end with them. The server runs on a thread of its own, as in
/// the test above, so a parse that never ends fails this test instead of
/// hanging it.
#[core::prelude::v1::test]
fn test_web_kotlin_ending_in_an_annotation_line_pins_spans_and_comment_bytes() {
    const PARSE_DEADLINE: Duration = Duration::from_secs(10);
    const ANSWER_DEADLINE: Duration = Duration::from_secs(20);
    // `// c\n@Ann` ends in a line-leading annotation the scanner cannot
    // finish, so the guard pads it; in `// c\n@Ann x` a space ends the
    // annotation, so it does not.
    let codes = ["// c\n@Ann", "// c\n@Ann x"];
    let (sender, answers) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        actix_rt::System::new().block_on(async move {
            let app = test::init_service(
                App::new()
                    .app_data(test_config_with_timeout(PARSE_DEADLINE))
                    .configure(configure_routes),
            )
            .await;
            for code in codes {
                let ast = json!({"id": "kt", "file_name": "a.kt", "code": code, "comment": false, "span": true});
                let comment = json!({"id": "kt", "file_name": "a.kt", "code": code});
                let requests = [
                    test::TestRequest::post()
                        .uri("/v1/ast")
                        .insert_header(ContentType::json())
                        .set_payload(ast.to_string()),
                    test::TestRequest::post()
                        .uri("/v1/comment")
                        .insert_header(ContentType::json())
                        .set_payload(comment.to_string()),
                    test::TestRequest::post()
                        .uri("/v1/comment?file_name=a.kt")
                        .insert_header(("content-type", "application/octet-stream"))
                        .set_payload(code),
                ];
                for request in requests {
                    let resp = test::call_service(&app, request.to_request()).await;
                    let status = resp.status();
                    if sender.send((status, test::read_body(resp).await)).is_err() {
                        return;
                    }
                }
            }
        });
    });
    let answer = |what: &str| {
        let (status, body) = answers
            .recv_timeout(ANSWER_DEADLINE)
            .unwrap_or_else(|error| panic!("{what}: the server did not answer: {error}"));
        assert_eq!(status, StatusCode::OK, "{what}");
        body
    };
    let comment_node = ast_leaf("line_comment", "// c", ast_span((1, 1), (1, 5), (0, 4)));
    let annotation = ast_node(
        "annotation",
        ast_span((2, 1), (2, 5), (5, 9)),
        vec![
            ast_leaf("@", "@", ast_span((2, 1), (2, 2), (5, 6))),
            ast_node(
                "user_type",
                ast_span((2, 2), (2, 5), (6, 9)),
                vec![ast_leaf(
                    "identifier",
                    "Ann",
                    ast_span((2, 2), (2, 5), (6, 9)),
                )],
            ),
        ],
    );

    // Padded: the parser read `// c\n@Ann\n`, 10 bytes. expected: the root
    // ends after that `\n`, at row 3 column 1 and byte 10, one past the
    // request's 9 bytes; the unfinished annotation is recovered into an
    // `ERROR` that ends with it at byte 9; comment removal returns the bytes
    // after `// c` with the appended `\n`.
    let padded: Value = serde_json::from_slice(&answer("padded /v1/ast")).unwrap();
    assert_eq!(
        padded,
        json!({
            "id": "kt",
            "language": "kotlin",
            "root": ast_node(
                "source_file",
                ast_span((1, 1), (3, 1), (0, 10)),
                vec![
                    comment_node.clone(),
                    ast_node("ERROR", ast_span((2, 1), (2, 5), (5, 9)), vec![annotation.clone()]),
                ],
            ),
        })
    );
    assert_eq!(
        answer("padded /v1/comment json"),
        Bytes::from_static(br#"{"id":"kt","language":"kotlin","code":"\n@Ann\n"}"#)
    );
    assert_eq!(
        answer("padded /v1/comment octet-stream"),
        Bytes::from_static(b"\n@Ann\n")
    );

    // Unpadded: the parser read the request's 11 bytes. expected: the root
    // ends with them, at row 2 column 7 and byte 11; `@Ann x` is an
    // annotated expression; comment removal returns the bytes after `// c`
    // and nothing more.
    let unpadded: Value = serde_json::from_slice(&answer("unpadded /v1/ast")).unwrap();
    assert_eq!(
        unpadded,
        json!({
            "id": "kt",
            "language": "kotlin",
            "root": ast_node(
                "source_file",
                ast_span((1, 1), (2, 7), (0, 11)),
                vec![
                    comment_node,
                    ast_node(
                        "annotated_expression",
                        ast_span((2, 1), (2, 7), (5, 11)),
                        vec![
                            annotation,
                            ast_leaf("identifier", "x", ast_span((2, 6), (2, 7), (10, 11))),
                        ],
                    ),
                ],
            ),
        })
    );
    assert_eq!(
        answer("unpadded /v1/comment json"),
        Bytes::from_static(br#"{"id":"kt","language":"kotlin","code":"\n@Ann x"}"#)
    );
    assert_eq!(
        answer("unpadded /v1/comment octet-stream"),
        Bytes::from_static(b"\n@Ann x")
    );
}

#[actix_rt::test]
async fn test_web_ast_accepts_uppercase_content_type() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/v1/ast")
        .insert_header(("content-type", "APPLICATION/JSON"))
        .set_payload(ast_request_body().to_string())
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body = test::read_body(resp).await;
    let parsed: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(parsed["id"], json!("ct-515"));
}

#[actix_rt::test]
async fn test_web_octet_stream_accepts_charset_suffix() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    // `application/octet-stream` with a parameter still matches the
    // octet-stream route by essence.
    let req = test::TestRequest::post()
        .uri("/v1/comment?file_name=foo.c")
        .insert_header(("content-type", "application/octet-stream; boundary=x"))
        .set_payload("int x;//c")
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
}

#[actix_rt::test]
async fn test_web_missing_content_type_yields_415() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    // No content-type header at all on a known endpoint: the default
    // service must return a diagnosable 415, not a bodyless 404.
    let req = test::TestRequest::post()
        .uri("/v1/ast")
        .set_payload(ast_request_body().to_string())
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    let body = test::read_body(resp).await;
    let body_str = String::from_utf8_lossy(&body);
    assert!(
        body_str.contains("Content-Type"),
        "415 body must name the offending header: {body_str}"
    );
}

#[actix_rt::test]
async fn test_web_wrong_content_type_yields_415() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    // A media type matching neither json nor octet-stream on a known
    // endpoint is a 415, distinguishable from a wrong URL.
    let req = test::TestRequest::post()
        .uri("/v1/metrics")
        .insert_header(("content-type", "text/plain"))
        .set_payload("int x = 1;")
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

#[actix_rt::test]
async fn test_web_unknown_url_still_404() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    // A genuinely unknown path remains a 404 even with a valid
    // content-type, so the 415 path does not swallow routing errors.
    let req = test::TestRequest::post()
        .uri("/does-not-exist")
        .insert_header(("content-type", "application/json"))
        .set_payload("{}")
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    // The app-level 404 now carries the uniform JSON `{error, id}` body
    // (#541) rather than the former bare `text/plain` "Not found".
    let body: Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
    assert_eq!(
        body,
        json!({"error": "Not found", "error_kind": "not_found", "id": ""})
    );
}

#[actix_rt::test]
async fn test_web_wrong_method_on_known_endpoint_yields_405() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    // A wrong HTTP method on a known POST-only endpoint is a method
    // error, not a content-type error: the default service must return
    // 405, distinguishable from the 415 a wrong/missing Content-Type
    // gets and the 404 an unknown URL gets.
    let req = test::TestRequest::default()
        .method(http::Method::PUT)
        .uri("/v1/metrics")
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::METHOD_NOT_ALLOWED);
    // RFC 9110 §15.5.6: a 405 MUST advertise the supported methods (#655).
    assert_eq!(
        resp.headers().get(http::header::ALLOW).unwrap(),
        "POST, OPTIONS",
        "405 must carry an Allow header naming the supported methods"
    );
    let body = test::read_body(resp).await;
    assert!(
        String::from_utf8_lossy(&body).contains("POST"),
        "405 body should name the accepted method"
    );
}

#[actix_rt::test]
async fn test_web_options_on_post_endpoint_yields_204_with_allow() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    // OPTIONS is the method-discovery verb: a POST-only resource answers
    // 204 No Content advertising its methods so clients can discover them
    // without triggering a 405 (#655).
    let req = test::TestRequest::default()
        .method(http::Method::OPTIONS)
        .uri("/v1/metrics")
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        resp.headers().get(http::header::ALLOW).unwrap(),
        "POST, OPTIONS",
        "OPTIONS must advertise the resource's supported methods"
    );
    let body = test::read_body(resp).await;
    assert!(body.is_empty(), "204 response must have no body");
}

#[actix_rt::test]
async fn test_web_wrong_method_on_get_endpoint_yields_405_with_allow() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    // A non-GET method on a GET-only resource is a 405 that MUST advertise
    // the supported methods, including the HEAD served alongside GET (#655).
    let req = test::TestRequest::post().uri("/v1/ping").to_request();

    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(
        resp.headers().get(http::header::ALLOW).unwrap(),
        "GET, HEAD, OPTIONS",
        "405 on a GET-only resource must advertise GET, HEAD, OPTIONS"
    );
    let body = test::read_body(resp).await;
    assert!(
        String::from_utf8_lossy(&body).contains("GET"),
        "405 body should name the accepted method"
    );
}

#[actix_rt::test]
async fn test_web_options_on_get_endpoint_yields_204_with_allow() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    // OPTIONS on a GET-only resource answers 204 advertising the full
    // method set (GET, HEAD, OPTIONS) for client method discovery (#655).
    let req = test::TestRequest::default()
        .method(http::Method::OPTIONS)
        .uri("/v1/ping")
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        resp.headers().get(http::header::ALLOW).unwrap(),
        "GET, HEAD, OPTIONS",
        "OPTIONS on a GET-only resource must advertise GET, HEAD, OPTIONS"
    );
    let body = test::read_body(resp).await;
    assert!(body.is_empty(), "204 response must have no body");
}

#[actix_rt::test]
async fn test_web_head_on_get_endpoints_matches_get() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    // RFC 9110 §9.3.2: HEAD must be answered wherever GET is supported,
    // returning the same status and headers as GET but no body (#644).
    // Uptime monitors and load balancers default to HEAD probes against
    // `/ping`, so this is the endpoint's primary use case.
    //
    // #647 forcing function: the probed paths are *derived* from the
    // `ROUTES` index — every route advertising `GET` — rather than a
    // hand-maintained list. A future GET route added to `ROUTES` (and so to
    // `register_endpoints`) is automatically HEAD-probed here; if it was
    // registered with a bare `web::get()` instead of the `get_resource`
    // helper, this test goes red on the missing HEAD. `/v1` (the index
    // itself) is now covered too, which the old hardcoded list omitted.
    let get_paths: Vec<&str> = ROUTES
        .iter()
        .filter(|entry| entry.methods.contains(&"GET"))
        .map(|entry| entry.path)
        .collect();
    assert!(
        get_paths.len() >= 4,
        "expected at least the four introspection GET routes, got {get_paths:?}"
    );
    for path in get_paths {
        let get_resp =
            test::call_service(&app, test::TestRequest::get().uri(path).to_request()).await;
        let get_status = get_resp.status();
        let get_content_type = get_resp
            .headers()
            .get("content-type")
            .map(|v| v.to_str().unwrap().to_owned());
        assert_eq!(get_status, StatusCode::OK, "GET {path} should be 200");
        let get_body = test::read_body(get_resp).await;

        let head_resp = test::call_service(
            &app,
            test::TestRequest::default()
                .method(http::Method::HEAD)
                .uri(path)
                .to_request(),
        )
        .await;
        assert_eq!(
            head_resp.status(),
            get_status,
            "HEAD {path} status must match GET",
        );
        assert_eq!(
            head_resp
                .headers()
                .get("content-type")
                .map(|v| v.to_str().unwrap().to_owned()),
            get_content_type,
            "HEAD {path} Content-Type must match GET",
        );
        // The GET handler is reached for HEAD, so the in-memory test
        // service returns the same body. On the wire actix's HTTP codec
        // drops the body for HEAD requests; `test::call_service` bypasses
        // that codec, so body-stripping is not observable here. Asserting
        // the body matches GET pins that HEAD shares the GET code path
        // (the regression was a 405 fallback, not a body mismatch).
        let head_body = test::read_body(head_resp).await;
        assert_eq!(
            head_body, get_body,
            "HEAD {path} must reach the GET handler and produce its body",
        );
    }
}

#[actix_rt::test]
async fn test_web_head_on_post_endpoint_still_405() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    // HEAD is only delegated to GET handlers; a POST-only endpoint must
    // still answer 405 naming the accepted method, so the GET-or-HEAD
    // guard does not accidentally widen the POST resources (#644).
    let req = test::TestRequest::default()
        .method(http::Method::HEAD)
        .uri("/v1/metrics")
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::METHOD_NOT_ALLOWED);
    let body = test::read_body(resp).await;
    assert!(
        String::from_utf8_lossy(&body).contains("POST"),
        "405 body should name the accepted method",
    );
}

// --- /v1 versioned routes; unprefixed aliases removed at 2.0 (#637) ------
//
// Built via the production `configure_routes`, so the `/v1` scope runs
// through the real route table, content-type guards, and per-resource
// `default_service` fallbacks. The unprefixed aliases were removed at 2.0
// (#637); the tests below pin that every bare path now 404s.

#[actix_rt::test]
async fn test_web_v1_ast_returns_expected_envelope() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    let payload = ast_request_body().to_string();
    let v1_resp = test::call_service(
        &app,
        test::TestRequest::post()
            .uri("/v1/ast")
            .insert_header(ContentType::json())
            .set_payload(payload)
            .to_request(),
    )
    .await;
    assert_eq!(v1_resp.status(), StatusCode::OK);
    let v1_body: Value = serde_json::from_slice(&test::read_body(v1_resp).await).unwrap();
    assert_eq!(v1_body["root"]["type"], json!("translation_unit"));
}

/// The unprefixed aliases were removed at 2.0 (#637): every bare path now
/// falls through to the app-level `404`, while its `/v1` twin still works.
#[actix_rt::test]
async fn test_web_unprefixed_routes_now_404() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    // The full former-alias surface mirrored from `register_endpoints` plus
    // the bare `/` index alias.
    let alias_paths = [
        "/",
        "/ast",
        "/comment",
        "/metrics",
        "/vcs",
        "/vcs/trend",
        "/vcs/jit",
        "/function",
        "/ping",
        "/version",
        "/languages",
    ];

    for path in alias_paths {
        // A bare path now matches no registered resource and 404s with the
        // uniform `{error, error_kind, id}` body — no deprecation headers,
        // because the alias scope is gone.
        let resp = test::call_service(&app, test::TestRequest::get().uri(path).to_request()).await;
        assert_eq!(
            resp.status(),
            StatusCode::NOT_FOUND,
            "unprefixed {path} must 404 now the alias is removed (#637)",
        );
        let headers_have_deprecation = resp.headers().contains_key("deprecation");
        let body = test::read_body(resp).await;
        assert!(
            !headers_have_deprecation,
            "unprefixed {path} must not carry a Deprecation header (alias removed)",
        );
        assert_uniform_error_body(&body, "");
        let parsed: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            parsed["error_kind"],
            json!("not_found"),
            "removed alias {path} must carry the not_found token",
        );
    }

    // The canonical `/v1` POST twin still works.
    let body = json!({"id": "v1", "file_name": "a.c", "code": "int x = 1;"}).to_string();
    let v1 = test::call_service(
        &app,
        test::TestRequest::post()
            .uri("/v1/metrics")
            .insert_header(ContentType::json())
            .set_payload(body)
            .to_request(),
    )
    .await;
    assert_eq!(v1.status(), StatusCode::OK, "the /v1 twin must still work");
    // And the /v1 routes never carried the deprecation headers.
    assert!(
        !v1.headers().contains_key("deprecation"),
        "/v1 routes must not carry a Deprecation header",
    );
}

#[actix_rt::test]
async fn test_web_v1_post_endpoints_return_200() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    // file_name selects the language; bodies are minimal but valid. The
    // distinct `id` per case lets us confirm the handler actually ran and
    // echoed our request, not just that *some* 200 was produced.
    let cases = [
        (
            "/v1/metrics",
            json!({"id": "id-metrics", "file_name": "a.c", "code": "int x = 1;"}),
        ),
        (
            "/v1/comment",
            json!({"id": "id-comment", "file_name": "a.c", "code": "int x = 1; // hi"}),
        ),
        (
            "/v1/function",
            json!({"id": "id-function", "file_name": "a.c", "code": "int f() { return 0; }"}),
        ),
    ];
    for (uri, body) in cases {
        let expected_id = body["id"].clone();
        let req = test::TestRequest::post()
            .uri(uri)
            .insert_header(ContentType::json())
            .set_payload(body.to_string())
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK, "{uri} should return 200");
        let parsed: Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
        assert_eq!(
            parsed["id"], expected_id,
            "{uri} should echo the request id"
        );
    }
}

#[actix_rt::test]
async fn test_web_v1_metrics_root_is_present_object() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    // `root` is a non-optional `FuncSpace` (#517) under the `root` envelope
    // key (#638): a successful response carries the unit-space object
    // directly, never `null`, and never under the misleading plural
    // `spaces`.
    let req = test::TestRequest::post()
        .uri("/v1/metrics")
        .insert_header(ContentType::json())
        .set_payload(json!({"id": "m", "file_name": "a.c", "code": "int x = 1;"}).to_string())
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
    assert_eq!(body["root"]["kind"], json!("unit"));
    assert!(
        body.get("spaces").is_none(),
        "the single root space must not be under the plural `spaces` key (#638)"
    );
}

#[actix_rt::test]
async fn test_web_v1_ping_works() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    // The `/v1/ping` route works; the unprefixed `/ping` alias was removed
    // at 2.0 (#637) and now 404s (covered by `test_web_unprefixed_routes_now_404`).
    let resp =
        test::call_service(&app, test::TestRequest::get().uri("/v1/ping").to_request()).await;
    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "GET /v1/ping should return 200"
    );
}

#[actix_rt::test]
async fn test_web_post_to_ping_yields_405() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    // `/v1/ping` is GET-only; its own `default_service` answers a method
    // error (not the 415 a content-type-guarded POST endpoint gives). The
    // unprefixed `/ping` alias is gone (#637), so a POST there is a 404.
    let resp =
        test::call_service(&app, test::TestRequest::post().uri("/v1/ping").to_request()).await;
    assert_eq!(
        resp.status(),
        StatusCode::METHOD_NOT_ALLOWED,
        "POST /v1/ping should return 405"
    );
    let body = test::read_body(resp).await;
    assert!(
        String::from_utf8_lossy(&body).contains("GET"),
        "405 body should name the accepted method"
    );
}

#[actix_rt::test]
async fn test_web_v1_unknown_url_still_404() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    let req = test::TestRequest::post()
        .uri("/v1/does-not-exist")
        .insert_header(ContentType::json())
        .set_payload("{}")
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[actix_rt::test]
async fn test_web_v1_index_shape() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    // `GET /v1` returns the machine-readable route index (#643): the issue's
    // pre-fix bug was that both `/v1` and `/` answered the app-level 404.
    let resp = test::call_service(&app, test::TestRequest::get().uri("/v1").to_request()).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();

    assert_eq!(body["service"], json!("bca-web"));
    assert_eq!(body["version"], json!(env!("CARGO_PKG_VERSION")));
    let routes = body["routes"].as_array().expect("routes must be an array");
    let paths: Vec<_> = routes.iter().map(|r| r["path"].as_str().unwrap()).collect();
    assert_eq!(
        paths,
        [
            "/v1",
            "/v1/ping",
            "/v1/version",
            "/v1/languages",
            "/v1/ast",
            "/v1/comment",
            "/v1/function",
            "/v1/metrics",
            "/v1/vcs",
            "/v1/vcs/trend",
            "/v1/vcs/jit",
        ]
    );
    // The index lists itself plus every other registered route.
    assert_eq!(
        routes.len(),
        ROUTES.len(),
        "index must serialize every ROUTES entry",
    );
    // Spot-check one entry's full shape so a silent field rename is caught.
    let self_entry = routes
        .iter()
        .find(|r| r["path"] == json!("/v1"))
        .expect("index must list itself");
    assert_eq!(self_entry["methods"], json!(["GET", "HEAD"]));
    assert!(
        self_entry["description"].is_string(),
        "each route needs a description",
    );
    // The vcs family — the documentation gap that motivated #643 — must be
    // discoverable from the index.
    for vcs_path in ["/v1/vcs", "/v1/vcs/trend", "/v1/vcs/jit"] {
        assert!(
            routes.iter().any(|r| r["path"] == json!(vcs_path)),
            "index must list {vcs_path}",
        );
    }
}

/// The route index must stay in lockstep with the actual routing table: a
/// new endpoint added to `register_endpoints` without a `ROUTES` entry (or
/// vice versa) would let the index silently drift from reality (#643). This
/// drives every advertised path through the live app and asserts it is
/// reachable (not the app-level 404), and that every method the index
/// advertises is honored.
#[actix_rt::test]
async fn test_web_v1_index_lists_every_registered_route() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    for entry in ROUTES {
        for method in entry.methods {
            let method = http::Method::from_bytes(method.as_bytes()).unwrap();
            let req = test::TestRequest::default()
                .method(method.clone())
                .uri(entry.path)
                .to_request();
            let resp = test::call_service(&app, req).await;
            // A registered route never produces the app-level 404; the POST
            // analysis routes answer 415 here (no Content-Type), but that is
            // the *resource's* fallback, proving the path is registered.
            assert_ne!(
                resp.status(),
                StatusCode::NOT_FOUND,
                "advertised route {method} {} must be registered",
                entry.path,
            );
            // The index also promises which methods a route honors. Every
            // registered resource carries a 405 fallback for methods it does
            // NOT accept (`guarded_post_fallback` / `get_only_method_not_allowed`),
            // so an advertised method that the resource rejects answers 405.
            // Asserting `!= 405` here makes a wrong `methods` entry in `ROUTES`
            // fail (e.g. advertising GET for a POST-only route): without this
            // the `!= 404` check alone passed for any method, since the
            // fallback's 405/415 is also not a 404.
            assert_ne!(
                resp.status(),
                StatusCode::METHOD_NOT_ALLOWED,
                "advertised method {method} on {} must be honored, not 405",
                entry.path,
            );
        }
    }
}

#[actix_rt::test]
async fn test_web_v1_index_head_matches_get() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    // HEAD must work on the index like every other GET route (#644).
    let get = test::call_service(&app, test::TestRequest::get().uri("/v1").to_request()).await;
    assert_eq!(get.status(), StatusCode::OK);
    let get_body = test::read_body(get).await;

    let head = test::call_service(
        &app,
        test::TestRequest::default()
            .method(http::Method::HEAD)
            .uri("/v1")
            .to_request(),
    )
    .await;
    assert_eq!(head.status(), StatusCode::OK);
    assert_eq!(
        test::read_body(head).await,
        get_body,
        "HEAD /v1 must reach the GET handler",
    );
}

#[actix_rt::test]
async fn test_web_index_unprefixed_alias_removed_404s() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    // The bare `/` index alias was removed at 2.0 (#637): it now 404s,
    // while `GET /v1` still serves the route index.
    let alias = test::call_service(&app, test::TestRequest::get().uri("/").to_request()).await;
    assert_eq!(
        alias.status(),
        StatusCode::NOT_FOUND,
        "the bare `/` index alias must 404 now it is removed (#637)",
    );
    assert!(
        !alias.headers().contains_key("deprecation"),
        "the removed `/` alias must not carry a Deprecation header",
    );

    let v1 = test::call_service(&app, test::TestRequest::get().uri("/v1").to_request()).await;
    assert_eq!(v1.status(), StatusCode::OK, "/v1 index must still work");
    let v1_body: Value = serde_json::from_slice(&test::read_body(v1).await).unwrap();
    assert_eq!(v1_body["service"], json!("bca-web"));
}

#[actix_rt::test]
async fn test_web_v1_wrong_content_type_yields_415() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    let req = test::TestRequest::post()
        .uri("/v1/metrics")
        .insert_header(("content-type", "text/plain"))
        .set_payload("int x = 1;")
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

#[actix_rt::test]
async fn test_web_v1_wrong_method_yields_405() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    let resp = test::call_service(
        &app,
        test::TestRequest::get().uri("/v1/metrics").to_request(),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::METHOD_NOT_ALLOWED);
    let body = test::read_body(resp).await;
    assert!(
        String::from_utf8_lossy(&body).contains("POST"),
        "405 body should name the accepted method"
    );
}

// --- Uniform JSON error body across every endpoint (issue #541) ---------
//
// The core regression guard: an error on a JSON endpoint, an
// octet-stream endpoint, a 415 (bad content-type) and a 405 (bad
// method) must ALL return a body parseable as `{error, id}` with the
// right status, so clients parse one error shape regardless of the
// success content-type.

/// Asserts `body` parses as the uniform `{error, error_kind, id}` shape
/// with a non-empty `error` string, a non-empty `error_kind` machine
/// token (#631), and `id == expected_id`.
fn assert_uniform_error_body(body: &[u8], expected_id: &str) {
    let parsed: Value = serde_json::from_slice(body)
        .expect("error body must be valid JSON `{error, error_kind, id}`");
    assert!(
        parsed["error"].as_str().is_some_and(|s| !s.is_empty()),
        "error body must carry a non-empty `error` string: {parsed}"
    );
    assert!(
        parsed["error_kind"].as_str().is_some_and(|s| !s.is_empty()),
        "error body must carry a non-empty `error_kind` token (#631): {parsed}"
    );
    assert_eq!(
        parsed["id"],
        json!(expected_id),
        "error body must echo the request id (empty when absent): {parsed}"
    );
}

#[actix_rt::test]
async fn test_web_error_body_uniform_across_endpoints() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    // 1) JSON endpoint, invalid language -> 422 JSON `{error, id}` with
    //    the echoed id (issue #634: the route matched, the entity is
    //    unprocessable, so it is not a 404).
    let json_req = test::TestRequest::post()
        .uri("/v1/metrics")
        .insert_header(ContentType::json())
        .set_payload(
            json!({"id": "err-json", "file_name": "x.unknown_ext", "code": "x"}).to_string(),
        )
        .to_request();
    let json_resp = test::call_service(&app, json_req).await;
    assert_eq!(json_resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_uniform_error_body(&test::read_body(json_resp).await, "err-json");

    // 2) Octet-stream endpoint, invalid language -> 422 JSON `{error,
    //    id}` (formerly a bare `text/plain` "error: ..." body). The
    //    octet-stream variants carry no id, so `id` is the empty string.
    let octet_req = test::TestRequest::post()
        .uri("/v1/metrics?file_name=x.unknown_ext")
        .insert_header(ContentType::octet_stream())
        .set_payload("int x = 1;")
        .to_request();
    let octet_resp = test::call_service(&app, octet_req).await;
    assert_eq!(octet_resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_uniform_error_body(&test::read_body(octet_resp).await, "");

    // 3) 415: a known endpoint with an unsupported content-type.
    let unsupported_req = test::TestRequest::post()
        .uri("/v1/metrics")
        .insert_header(("content-type", "text/plain"))
        .set_payload("int x = 1;")
        .to_request();
    let unsupported_resp = test::call_service(&app, unsupported_req).await;
    assert_eq!(
        unsupported_resp.status(),
        StatusCode::UNSUPPORTED_MEDIA_TYPE
    );
    assert_uniform_error_body(&test::read_body(unsupported_resp).await, "");

    // 4) 405: a wrong method on a POST-only endpoint.
    let method_resp = test::call_service(
        &app,
        test::TestRequest::get().uri("/v1/metrics").to_request(),
    )
    .await;
    assert_eq!(method_resp.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_uniform_error_body(&test::read_body(method_resp).await, "");
}

// --- Success envelope carries id + canonical language slug (#541) -------

#[actix_rt::test]
async fn test_web_function_envelope_carries_id_and_language_slug() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    // A `.cpp` file must report the #540 canonical slug `cpp`, plus the
    // echoed id and the `spans` result key.
    let req = test::TestRequest::post()
        .uri("/v1/function")
        .insert_header(ContentType::json())
        .set_payload(
            json!({"id": "fn-env", "file_name": "a.cpp", "code": "int f() { return 0; }"})
                .to_string(),
        )
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
    assert_eq!(body["id"], json!("fn-env"));
    assert_eq!(body["language"], json!("cpp"));
    assert!(body["spans"].is_array(), "function envelope keeps `spans`");
}

#[actix_rt::test]
async fn test_web_comment_envelope_carries_id_and_language_slug() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/v1/comment")
        .insert_header(ContentType::json())
        .set_payload(
            json!({"id": "cm-env", "file_name": "a.cpp", "code": "int x = 1; // c"}).to_string(),
        )
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
    assert_eq!(body["id"], json!("cm-env"));
    // Reports the *guessed* language slug (`cpp`), not the internal
    // `ccomment` grammar the comment-removal path swaps in.
    assert_eq!(body["language"], json!("cpp"));
    assert!(
        body.get("code").is_some(),
        "comment envelope keeps the `code` result key"
    );
}

// --- #654: every analysis endpoint echoes the resolved language ---------

#[actix_rt::test]
async fn test_web_all_analysis_endpoints_echo_language() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    // /ast, /comment, /function, and /metrics must all echo the resolved
    // language slug (#654 brings /ast into line with the other three). A
    // `.cpp` source resolves to the `cpp` slug everywhere.
    let cases = [
        (
            "/v1/ast",
            json!({"id": "p", "file_name": "a.cpp", "code": "int x = 1;", "comment": false, "span": false}),
        ),
        (
            "/v1/comment",
            json!({"id": "p", "file_name": "a.cpp", "code": "int x = 1; // c"}),
        ),
        (
            "/v1/function",
            json!({"id": "p", "file_name": "a.cpp", "code": "int f() { return 0; }"}),
        ),
        (
            "/v1/metrics",
            json!({"id": "p", "file_name": "a.cpp", "code": "int x = 1;"}),
        ),
    ];
    for (uri, body) in cases {
        let req = test::TestRequest::post()
            .uri(uri)
            .insert_header(ContentType::json())
            .set_payload(body.to_string())
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK, "{uri} should 200");
        let parsed: Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
        assert_eq!(
            parsed["language"],
            json!("cpp"),
            "{uri} must echo the resolved language slug (#654)",
        );
    }
}

// --- #633: unknown payload fields are rejected, naming the offender -----

#[actix_rt::test]
async fn octet_query_errors_distinguish_unknown_keys_from_missing_fields() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    for (uri, expected) in [
        ("/v1/metrics?file_name=a.c&unit=true", "unknown_field"),
        ("/v1/metrics?scope=file", "bad_query"),
    ] {
        let req = test::TestRequest::post()
            .uri(uri)
            .insert_header(ContentType::octet_stream())
            .set_payload("int x;")
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "{uri}");
        let body = test::read_body(resp).await;
        assert_uniform_error_body(&body, "");
        let parsed: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(parsed["error_kind"], expected, "{uri}: {parsed}");
    }
}

#[actix_rt::test]
async fn invalid_scope_text_cannot_impersonate_an_unknown_field() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/v1/metrics")
        .set_json(json!({"file_name": "a.c", "code": "", "scope": "unknown field `unit`"}))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let parsed: Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
    assert_eq!(parsed["error_kind"], json!("bad_request"));
}

#[actix_rt::test]
async fn test_web_unknown_field_400s_naming_the_key() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    // A typo'd field (`long_widnow`) on `/vcs` must 400 — not silently
    // drop the key and compute with defaults — naming the offender in the
    // human `error` and carrying the `unknown_field` machine token (#633 /
    // #631).
    let req = test::TestRequest::post()
        .uri("/v1/vcs")
        .insert_header(ContentType::json())
        .set_payload(
            json!({"id": "x", "repo_path": "/tmp/whatever", "long_widnow": "banana"}).to_string(),
        )
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(
        resp.status(),
        StatusCode::BAD_REQUEST,
        "an unknown field must 400, not silently use defaults (#633)"
    );
    let body = test::read_body(resp).await;
    assert_uniform_error_body(&body, "");
    let parsed: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        parsed["error_kind"],
        json!("unknown_field"),
        "an unknown field must carry the unknown_field token (#631/#633)"
    );
    assert!(
        parsed["error"]
            .as_str()
            .is_some_and(|e| e.contains("long_widnow")),
        "the 400 must name the offending key, got: {parsed}"
    );

    // The stale `unit` metrics flag is now an unknown field (#638 renamed
    // it to `scope`), so sending it 400s naming `unit` (migration note).
    let req = test::TestRequest::post()
        .uri("/v1/metrics")
        .insert_header(ContentType::json())
        .set_payload(
            json!({"id": "x", "file_name": "a.c", "code": "int x = 1;", "unit": false}).to_string(),
        )
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let parsed: Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
    assert_eq!(parsed["error_kind"], json!("unknown_field"));
    assert!(
        parsed["error"].as_str().is_some_and(|e| e.contains("unit")),
        "the stale `unit` flag must be named as the offender, got: {parsed}"
    );
}

// --- `scope` query flag: `full` / `file` (#638) -------------------------

#[actix_rt::test]
async fn test_web_metrics_plain_scope_flag_accepts_full_and_file() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    // `scope=file` (and case variants) returns the file-level root only:
    // the response's nested `spaces` list is empty. `scope=full`/absent
    // keep the full tree, which for this single-function source has a
    // non-empty nested `spaces` array. The root sits under `root` (#638).
    let post_scope = |scope: Option<&str>| {
        let uri = match scope {
            Some(v) => format!("/v1/metrics?file_name=u.py&scope={v}"),
            None => "/v1/metrics?file_name=u.py".to_string(),
        };
        test::TestRequest::post()
            .uri(&uri)
            .insert_header(ContentType::octet_stream())
            .set_payload("def foo():\n    pass\n")
            .to_request()
    };

    for file in ["file", "FILE", "File"] {
        let resp = test::call_service(&app, post_scope(Some(file))).await;
        assert_eq!(resp.status(), StatusCode::OK, "scope={file} should be 200");
        let body: Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
        assert_eq!(
            body["root"]["spaces"],
            json!([]),
            "scope={file} should clear the nested children"
        );
    }

    for full in ["full", "FULL"] {
        let resp = test::call_service(&app, post_scope(Some(full))).await;
        assert_eq!(resp.status(), StatusCode::OK, "scope={full} should be 200");
        let body: Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
        assert!(
            body["root"]["spaces"]
                .as_array()
                .is_some_and(|s| !s.is_empty()),
            "scope={full} should keep the nested children"
        );
    }

    // Absent defaults to `full` (full tree).
    let resp = test::call_service(&app, post_scope(None)).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
    assert!(
        body["root"]["spaces"]
            .as_array()
            .is_some_and(|s| !s.is_empty())
    );
}

#[actix_rt::test]
async fn test_web_metrics_plain_scope_flag_rejects_unknown() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    // The pre-2.0 boolean truthy/falsy set (`true`/`false`/`1`/`0`) is
    // gone (#638); only `full`/`file` are accepted. Any other value is a
    // 400 with the uniform JSON error body carrying the
    // `invalid_scope_flag` token.
    for bad in ["true", "false", "1", "0", "yes", "bogus"] {
        let req = test::TestRequest::post()
            .uri(&format!("/v1/metrics?file_name=u.py&scope={bad}"))
            .insert_header(ContentType::octet_stream())
            .set_payload("def foo():\n    pass\n")
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "scope={bad} should be rejected with 400"
        );
        let body = test::read_body(resp).await;
        assert_uniform_error_body(&body, "");
        let parsed: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            parsed["error_kind"],
            json!("invalid_scope_flag"),
            "scope={bad} should carry the invalid_scope_flag token"
        );
    }
}

// --- Introspection endpoints (#541; unprefixed aliases removed #637) -----

#[actix_rt::test]
async fn test_web_version_endpoint_reports_server_and_library() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    for uri in ["/v1/version"] {
        let resp = test::call_service(&app, test::TestRequest::get().uri(uri).to_request()).await;
        assert_eq!(resp.status(), StatusCode::OK, "GET {uri} should return 200");
        let body: Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
        assert_eq!(
            body["server"],
            json!(env!("CARGO_PKG_VERSION")),
            "{uri} should report the server crate version"
        );
        assert_eq!(
            body["library"],
            json!(big_code_analysis::VERSION),
            "{uri} should report the library version"
        );
    }
}

#[actix_rt::test]
async fn test_web_languages_endpoint_lists_slugs_and_extensions() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    for uri in ["/v1/languages"] {
        let resp = test::call_service(&app, test::TestRequest::get().uri(uri).to_request()).await;
        assert_eq!(resp.status(), StatusCode::OK, "GET {uri} should return 200");
        let body: Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
        let languages = body["languages"]
            .as_array()
            .expect("`languages` must be an array");
        assert!(!languages.is_empty(), "language list must not be empty");

        // A known language reported by its #540 slug, with a known
        // extension present in its extension list.
        let cpp = languages
            .iter()
            .find(|entry| entry["name"] == json!("cpp"))
            .expect("`cpp` must be listed by its canonical slug");
        let exts: Vec<&str> = cpp["extensions"]
            .as_array()
            .expect("extensions must be an array")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(
            exts.contains(&"cpp"),
            "cpp extensions should include `cpp`: {exts:?}"
        );

        // The opt-in Mozilla C++ dialect (#720) is name-selectable and
        // owns no extension, yet must still be listed for parity with the
        // Python `supported_languages()` surface. Under the pre-#720
        // `!extensions().is_empty()` filter it would be wrongly dropped,
        // so this also guards that the listing predicate is "not an
        // internal helper", not "has an extension".
        let mozcpp = languages
            .iter()
            .find(|entry| entry["name"] == json!("mozcpp"))
            .expect("`mozcpp` must be listed despite owning no extensions");
        assert_eq!(
            mozcpp["extensions"],
            json!([]),
            "mozcpp owns no file extensions"
        );
    }
}

#[actix_rt::test]
async fn test_web_introspection_endpoints_reject_post_with_405() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;

    // The introspection resources are GET-only; a POST must hit their
    // own `default_service` and answer a uniform JSON 405.
    for uri in ["/v1/version", "/v1/languages"] {
        let resp = test::call_service(&app, test::TestRequest::post().uri(uri).to_request()).await;
        assert_eq!(
            resp.status(),
            StatusCode::METHOD_NOT_ALLOWED,
            "POST {uri} should return 405"
        );
        assert_uniform_error_body(&test::read_body(resp).await, "");
    }
}

// --- POST /vcs (issue #328) ----------------------------------------------

/// Build a throwaway git repo with one file committed ~5 days ago
/// (within both default windows). Commit dates are relative to wall
/// clock because `/vcs` uses wall-clock `now` by default.
fn build_temp_repo() -> tempfile::TempDir {
    build_temp_repo_with_env(&[])
}

/// [`build_temp_repo`] with extra environment on every `git`, so a test
/// can point the fixture at a hostile host configuration and check it
/// is not read.
fn build_temp_repo_with_env(env: &[(&str, &str)]) -> tempfile::TempDir {
    use std::time::{SystemTime, UNIX_EPOCH};

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("after epoch")
        .as_secs();
    let date = format!("@{} +0000", now - 5 * 86_400);
    let dir = tempfile::tempdir().expect("tempdir");
    let git = |args: &[&str]| {
        let ok = fixture_git()
            .args(args)
            .current_dir(dir.path())
            .envs(env.iter().copied())
            .env("GIT_AUTHOR_NAME", "Ada")
            .env("GIT_AUTHOR_EMAIL", "ada@example.com")
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_NAME", "Ada")
            .env("GIT_COMMITTER_EMAIL", "ada@example.com")
            .env("GIT_COMMITTER_DATE", &date)
            .envs(isolated_git_env())
            .status()
            .expect("spawn git")
            .success();
        assert!(ok, "git {args:?} failed");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "commit.gpgsign", "false"]);
    std::fs::write(dir.path().join("work.rs"), "fn a() {}\n").expect("write");
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "add work"]);
    dir
}

/// A `git` with every `GIT_*` variable the test process inherited
/// removed: git exports `GIT_DIR` and `GIT_INDEX_FILE` to its hooks, and
/// `GIT_DIR` to `git rebase --exec` in a linked worktree, and inherited
/// they outrank `current_dir`, so a fixture's `init`, `add` and `commit`
/// wrote into the checkout running the test (#1846). Every fixture `git`
/// here — both repository builders and the read-backs — starts from this;
/// the caller's environment and the fixture's own identity go on after,
/// so what a caller means to set still reaches git. Mirrors
/// `big-code-analysis-cli/tests/common/git_fixture.rs`, which does not
/// cross crates.
fn fixture_git() -> std::process::Command {
    let mut cmd = std::process::Command::new("git");
    for (key, _) in std::env::vars_os() {
        if is_git_var(&key) {
            cmd.env_remove(key);
        }
    }
    cmd
}

/// Whether `key` names a `GIT_*` variable. Byte-wise on the encoded
/// name, so a non-UTF-8 name is still read; ASCII-case-insensitive on
/// Windows, where environment names are.
fn is_git_var(key: &std::ffi::OsStr) -> bool {
    let bytes = key.as_encoded_bytes();
    let Some(prefix) = bytes.get(..4) else {
        return false;
    };
    if cfg!(windows) {
        prefix.eq_ignore_ascii_case(b"GIT_")
    } else {
        prefix == b"GIT_"
    }
}

/// `is_git_var` reads the name's first four bytes, so a short name, a
/// name that merely starts `GIT` (`GITHUB_TOKEN`) and an empty one are
/// not git's; a lowercase spelling is on Windows alone, where
/// environment names are case-insensitive. Host-independent, so the
/// Windows branch runs there while the child reruns stay unix-only.
#[core::prelude::v1::test]
fn is_git_var_reads_the_prefix_as_the_host_does() {
    use std::ffi::OsStr;
    assert!(is_git_var(OsStr::new("GIT_DIR")));
    assert!(is_git_var(OsStr::new("GIT_")));
    assert!(!is_git_var(OsStr::new("GITHUB_TOKEN")));
    assert!(!is_git_var(OsStr::new("GIT")));
    assert!(!is_git_var(OsStr::new("")));
    assert_eq!(is_git_var(OsStr::new("git_dir")), cfg!(windows));
}

/// The environment that keeps the host's git configuration away from a
/// fixture `git`, applied after the caller's so no caller can switch it
/// back on: no global file (which also covers
/// `$XDG_CONFIG_HOME/git/config`), no system file, and the two per-user
/// files that are not configuration — `core.excludesFile` and
/// `core.attributesFile` default to `$XDG_CONFIG_HOME/git/…` and are
/// read whatever the first two say — pinned to `/dev/null`. The
/// `gpgsign` pin each fixture writes cannot cover `git init` itself
/// (#1771). Mirrors `big-code-analysis-cli/tests/common/git_fixture.rs`,
/// which does not cross crates.
fn isolated_git_env() -> [(&'static str, &'static str); 7] {
    [
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_CONFIG_COUNT", "2"),
        ("GIT_CONFIG_KEY_0", "core.excludesFile"),
        ("GIT_CONFIG_VALUE_0", "/dev/null"),
        ("GIT_CONFIG_KEY_1", "core.attributesFile"),
        ("GIT_CONFIG_VALUE_1", "/dev/null"),
    ]
}

/// A host whose git configuration breaks any fixture that reads it.
/// Byte-identical to `HostileGitHost` in
/// `big-code-analysis-cli/tests/common/git_fixture.rs`, whose doc
/// comment explains each entry: the `XDG_CONFIG_HOME/git/ignore` guards
/// the `GIT_CONFIG_COUNT` pin (read, `git add .` stages nothing and the
/// first commit fails), the (unix-only) `core.hooksPath` hooks and the
/// `[user]` sentinel — read back by `git config` — guard
/// `GIT_CONFIG_GLOBAL` and `GIT_CONFIG_NOSYSTEM`; the `[init]` section
/// and the author are overridden by a fixture's own `-b main` and
/// `GIT_AUTHOR_NAME`. Paths are written with forward slashes so the
/// file parses on Windows.
struct HostileGitHost {
    dir: tempfile::TempDir,
    global: String,
    system: String,
}

impl HostileGitHost {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let hooks = dir.path().join("hooks");
        std::fs::create_dir(&hooks).expect("mkdir hooks");
        let hooks_pin = install_hooks(&hooks);
        let excludes = dir.path().join("excludes");
        std::fs::write(&excludes, "*\n").expect("write excludes");
        let xdg_git = dir.path().join("git");
        std::fs::create_dir(&xdg_git).expect("mkdir xdg git");
        std::fs::write(xdg_git.join("ignore"), "*\n").expect("write xdg ignore");
        let hostile = format!(
            "[core]\n{hooks_pin}\texcludesFile = {}\n\
             [init]\n\tdefaultBranch = hostile\n\
             [user]\n\tname = HOSTILE\n\temail = hostile@example.invalid\n",
            config_path(&excludes)
        );
        let global = dir.path().join(".gitconfig");
        std::fs::write(&global, &hostile).expect("write global config");
        let system = dir.path().join("system.cfg");
        std::fs::write(&system, &hostile).expect("write system config");
        let utf8 = |path: &std::path::Path| {
            path.to_str()
                .expect("tempdir path is valid UTF-8")
                .to_owned()
        };
        let (global, system) = (utf8(&global), utf8(&system));
        Self {
            dir,
            global,
            system,
        }
    }

    /// Environment under which a `git` that reads host configuration
    /// reads this host's. Handing it to a fixture's caller-environment
    /// parameter also pins that the isolation is applied after it.
    fn env(&self) -> [(&str, &str); 4] {
        let home = self
            .dir
            .path()
            .to_str()
            .expect("tempdir path is valid UTF-8");
        [
            ("HOME", home),
            ("XDG_CONFIG_HOME", home),
            ("GIT_CONFIG_GLOBAL", &self.global),
            ("GIT_CONFIG_SYSTEM", &self.system),
        ]
    }
}

/// `path` as a git config value: forward slashes only, since a backslash
/// in a value is an escape and git rejects an unknown one.
fn config_path(path: &std::path::Path) -> String {
    path.to_str()
        .expect("tempdir path is valid UTF-8")
        .replace('\\', "/")
}

/// Write the failing hooks into `hooks` and return the `core.hooksPath`
/// line naming them; the hooks are POSIX shell scripts, so elsewhere the
/// line is empty.
#[cfg(unix)]
fn install_hooks(hooks: &std::path::Path) -> String {
    use std::os::unix::fs::PermissionsExt;

    for hook in ["pre-commit", "post-commit", "reference-transaction"] {
        let path = hooks.join(hook);
        std::fs::write(&path, "#!/bin/sh\nexit 1\n").expect("write hook");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("chmod hook");
    }
    format!("\thooksPath = {}\n", config_path(hooks))
}

#[cfg(not(unix))]
fn install_hooks(_hooks: &std::path::Path) -> String {
    String::new()
}

/// `git config --get user.name` in `repo` under `env` plus the fixtures'
/// isolation must find nothing: exit status exactly 1, git's "key not
/// set" — a config file git cannot parse exits 128, which a bare
/// non-zero check would read as isolated — and empty stdout. This is
/// what guards `GIT_CONFIG_GLOBAL` and `GIT_CONFIG_NOSYSTEM` where there
/// are no hooks, since the pinned `core.excludesFile` overrides the
/// host's.
fn assert_no_user_name(repo: &std::path::Path, env: &[(&str, &str)]) {
    let out = fixture_git()
        .args(["config", "--get", "user.name"])
        .current_dir(repo)
        .envs(env.iter().copied())
        .envs(isolated_git_env())
        .output()
        .expect("spawn git config");
    assert_eq!(
        out.status.code(),
        Some(1),
        "git config --get user.name: expected exit 1 (unset); stdout {:?}, stderr {:?}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        out.stdout.is_empty(),
        "the fixture's git read the host's user.name: {:?}",
        String::from_utf8_lossy(&out.stdout)
    );
}

/// `git log -1 --format=<format>` in `repo` under `env` plus the same
/// isolation the fixtures use, trimmed. A bare read-back would inherit
/// the host's configuration, where a `log.decorate = full` changes `%D`.
fn git_head(repo: &std::path::Path, format: &str, env: &[(&str, &str)]) -> String {
    git_output(repo, &["log", "-1", &format!("--format={format}")], env)
}

/// The `/vcs` fixture's `git` must not read the host's configuration,
/// and must not let a caller's environment switch it back on (#1771).
///
/// The fixture's own assertions do the discriminating: read, the host's
/// `XDG_CONFIG_HOME/git/ignore` makes `git add .` stage nothing so the
/// commit fails, and on unix its `core.hooksPath` aborts the commit
/// besides; [`assert_no_user_name`] covers the global and system
/// variables where there are no hooks. The `%an %D` assertion cannot
/// fail from host configuration being read — `GIT_AUTHOR_NAME` decides
/// `%an` and `-b main` overrides `init.defaultBranch` — so it only pins
/// that the fixture produced its commit on `main`.
#[actix_rt::test]
async fn build_temp_repo_ignores_the_hosts_global_and_system_config() {
    let host = HostileGitHost::new();
    let repo = build_temp_repo_with_env(&host.env());
    assert_no_user_name(repo.path(), &host.env());
    assert_eq!(
        git_head(repo.path(), "%an %D", &host.env()),
        "Ada HEAD -> main"
    );
}

/// Both fixtures alone, read back through their own `git`: the `/vcs`
/// repository holds one commit and the trend repository two, each on
/// `main` with its files tracked. The target the child-process tests
/// below re-run, so it spawns no server. Spelled through the prelude
/// because this file imports `actix_web::test`, whose async-test
/// attribute macro a bare `#[test]` would resolve to.
#[core::prelude::v1::test]
fn fixtures_build_their_repos() {
    let vcs = build_temp_repo();
    assert_eq!(git_head(vcs.path(), "%an %D", &[]), "Ada HEAD -> main");
    assert_eq!(git_output(vcs.path(), &["ls-files"], &[]), "work.rs");
    let trend = build_trend_repo();
    assert_eq!(
        git_output(trend.path(), &["rev-list", "--count", "HEAD"], &[]),
        "2"
    );
    assert_eq!(
        git_output(trend.path(), &["ls-files"], &[]),
        "early.rs\nlate.rs"
    );
}

/// `git <args>` in `repo` under `env` plus the fixtures' isolation,
/// trimmed.
fn git_output(repo: &std::path::Path, args: &[&str], env: &[(&str, &str)]) -> String {
    let out = fixture_git()
        .args(args)
        .current_dir(repo)
        .envs(env.iter().copied())
        .envs(isolated_git_env())
        .output()
        .expect("spawn git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// The `git` that builds and reads the victim repository: its own
/// removal loop over the inherited `GIT_*` variables, so a defect in
/// [`fixture_git`]'s loop cannot reach it (the two share only the
/// `is_git_var` prefix test), and the host's configuration kept away,
/// the per-user ignore and attributes files included, since those are
/// read whatever the global and system variables say and a host
/// `XDG_CONFIG_HOME/git/ignore` of `*` would fail the victim's `git
/// add` before the child under test ever ran.
#[cfg(unix)]
fn clean_git(dir: &std::path::Path, args: &[&str]) -> String {
    let mut cmd = std::process::Command::new("git");
    for (key, _) in std::env::vars_os() {
        if is_git_var(&key) {
            cmd.env_remove(key);
        }
    }
    let out = cmd
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@x",
            "-c",
            "core.excludesFile=/dev/null",
            "-c",
            "core.attributesFile=/dev/null",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("spawn git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Re-runs [`fixtures_build_their_repos`] in a child test binary with
/// `vars` exported, and asserts that it passed. A test cannot set its
/// own process's environment without `unsafe`, and the fixtures read it
/// through `Command`, so the variables are set on a child instead. The
/// name is module-qualified: libtest's `--exact` matches the full path.
#[cfg(unix)]
fn rerun_fixture_test_with(vars: &[(&str, std::path::PathBuf)]) {
    let child = format!(
        "{}::fixtures_build_their_repos",
        module_path!()
            .strip_prefix(concat!(env!("CARGO_CRATE_NAME"), "::"))
            .expect("the test module is nested under the crate root")
    );
    let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", &child, "--format", "pretty"])
        .envs(vars.iter().map(|(k, v)| (k, v)))
        .output()
        .expect("spawn the child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("test result: ok. 1 passed"),
        "{child} must pass with {vars:?} inherited; stdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A hook, and `git rebase --exec` in a linked worktree, export `GIT_DIR`
/// and `GIT_INDEX_FILE`, and both outrank `current_dir` (#1846). The
/// fixture test is re-run in a child with that pair naming another
/// repository: the child must pass, and that repository must come
/// through untouched. Verified by revert: without the scrub in
/// `fixture_git` the child's `init`, `add` and `commit` land in the
/// victim — its HEAD moves and its index lists the fixtures' files.
#[cfg(unix)]
#[core::prelude::v1::test]
fn fixtures_ignore_an_inherited_repository() {
    let victim = tempfile::tempdir().expect("tempdir");
    std::fs::write(victim.path().join("keep.rs"), "fn keep() {}\n").expect("write");
    clean_git(victim.path(), &["init", "-q", "-b", "main"]);
    clean_git(victim.path(), &["add", "keep.rs"]);
    clean_git(victim.path(), &["commit", "-q", "-m", "victim"]);
    let state = || {
        (
            clean_git(victim.path(), &["rev-parse", "HEAD"]),
            clean_git(victim.path(), &["ls-files", "-s"]),
        )
    };
    let before = state();
    assert!(before.1.contains("keep.rs"), "the victim tracks keep.rs");
    let git_dir = victim.path().join(".git");
    rerun_fixture_test_with(&[
        ("GIT_DIR", git_dir.clone()),
        ("GIT_INDEX_FILE", git_dir.join("index")),
    ]);
    assert_eq!(state(), before, "the inherited repository was written to");
}

/// `GIT_OBJECT_DIRECTORY`, which a `receive-pack` quarantine hook
/// exports, replaces the object store git reads; once the quarantine it
/// names is gone, discovery itself fails with `not a git repository`.
/// The fixture test is re-run in a child with it naming a directory
/// whose parent does not exist either: `git init` creates one missing
/// level of an object directory, so a path one level down would let the
/// unscrubbed fixtures succeed. Kept apart from the repository case
/// above: a fixture that failed to start would leave that case's victim
/// untouched for the wrong reason. Verified by revert: without the
/// scrub the child's `git init` fails.
#[cfg(unix)]
#[core::prelude::v1::test]
fn fixtures_ignore_an_inherited_object_directory() {
    let gone = tempfile::tempdir().expect("tempdir");
    rerun_fixture_test_with(&[(
        "GIT_OBJECT_DIRECTORY",
        gone.path().join("gone").join("quarantine"),
    )]);
    // Pins the path, not only the child's success: a git that created
    // both levels, or a scrub that dropped the variable only after
    // `init`, would pass the rerun and leave the directory behind.
    assert!(
        !gone.path().join("gone").exists(),
        "the fixture's git used the inherited object directory"
    );
}

#[actix_rt::test]
async fn test_web_vcs_ranks_files() {
    let repo = build_temp_repo();
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .service(web::resource("/vcs").route(web::post().to(vcs_json))),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/vcs")
        .insert_header(ContentType::json())
        .set_json(json!({ "id": "req-1", "repo_path": repo.path().to_str().unwrap() }))
        .to_request();
    let res: Value = test::call_and_read_body_json(&app, req).await;
    assert_eq!(res["id"], "req-1");
    assert_eq!(res["long_window_days"], 365);
    // The four constant stamps live once on the envelope (#635) and are
    // never repeated on a row.
    assert_eq!(res["recent_window_days"], 90);
    assert!(res["vcs_schema_version"].is_number());
    assert!(res["risk_score_version"].is_number());
    let files = res["files"].as_array().expect("files array");
    let work = files
        .iter()
        .find(|f| f["path"] == "work.rs")
        .expect("work.rs ranked");
    // The per-file metrics sit under a nested `vcs` key (#684), not
    // flattened beside `path`.
    let work_vcs = &work["vcs"];
    assert_eq!(work_vcs["commits_long"], 1);
    assert_eq!(work_vcs["commits_recent"], 1);
    for constant in [
        "vcs_schema_version",
        "risk_score_version",
        "long_window_days",
        "recent_window_days",
    ] {
        assert!(
            work.get(constant).is_none() && work_vcs.get(constant).is_none(),
            "constant `{constant}` must not be duplicated per row (#635)"
        );
    }
    // The bus-factor aggregate ships alongside the ranked files (#332):
    // one solo author over one file ⇒ repo bus factor 1.
    let bus_factor = &res["vcs_aggregate"]["bus_factor"];
    assert_eq!(bus_factor["repo"]["bus_factor"], 1);
    assert_eq!(bus_factor["repo"]["files"], 1);
    assert_eq!(bus_factor["bus_factor_schema_version"], 2);
}

#[actix_rt::test]
async fn test_web_vcs_bad_bus_factor_threshold_is_400() {
    // A threshold outside (0, 1) is a client mistake, so the new
    // `InvalidBusFactorThreshold` error must map to 400, not 500 (#332).
    let repo = build_temp_repo();
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .service(web::resource("/vcs").route(web::post().to(vcs_json))),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/vcs")
        .insert_header(ContentType::json())
        .set_json(json!({
            "id": "req-bf",
            "repo_path": repo.path().to_str().unwrap(),
            "bus_factor_threshold": 1.5,
        }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[actix_rt::test]
async fn test_web_vcs_bad_file_types_is_400() {
    // An unparseable file-type scope is a client mistake, so the new
    // `InvalidFileTypeScope` error must map to 400, not 500 (#576) — the
    // same class of regression `test_web_vcs_bad_bus_factor_threshold_is_400`
    // guards for #332. An empty string normalises to no scope.
    let repo = build_temp_repo();
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .service(web::resource("/vcs").route(web::post().to(vcs_json))),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/vcs")
        .insert_header(ContentType::json())
        .set_json(json!({
            "id": "req-ft",
            "repo_path": repo.path().to_str().unwrap(),
            "file_types": "",
        }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[actix_rt::test]
async fn test_web_vcs_bad_window_is_400() {
    // An unparseable window is a client mistake, so `InvalidWindow` must
    // map to 400, not 500 — the same regression class #641 makes
    // structural via `vcs::Error::is_client_input`.
    let repo = build_temp_repo();
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .service(web::resource("/vcs").route(web::post().to(vcs_json))),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/vcs")
        .insert_header(ContentType::json())
        .set_json(json!({
            "id": "req-win",
            "repo_path": repo.path().to_str().unwrap(),
            "long_window": "not-a-window",
        }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[actix_rt::test]
async fn test_web_vcs_bad_repo_path_is_consistently_400() {
    // Issue #653: a nonexistent `repo_path` (the most common client error —
    // a typo) and an existing-but-non-repo directory must BOTH answer a
    // consistent client-input 400. Before the fix the nonexistent path fell
    // through to a 500 (`gix::discover` maps a missing directory to the
    // environment-level `OpenRepository`), while the existing non-repo dir
    // already 400'd — so a typo'd path paged on-call for the client's own
    // mistake.
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .service(web::resource("/vcs").route(web::post().to(vcs_json))),
    )
    .await;
    // An existing directory that is definitely not a git repo. A fresh temp
    // dir is empty and outside any enclosing repository.
    let non_repo = tempfile::tempdir().expect("tempdir");
    let cases = [
        ("nonexistent", "/tmp/bca-does-not-exist-652653-xyzzy"),
        (
            "existing-non-repo",
            non_repo.path().to_str().expect("utf-8 temp path"),
        ),
    ];
    for (label, repo_path) in cases {
        let req = test::TestRequest::post()
            .uri("/vcs")
            .insert_header(ContentType::json())
            .set_json(json!({ "id": "rp", "repo_path": repo_path }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "a {label} repo_path must be a 400, not a 500 (#653)"
        );
        let body: Value = test::read_body_json(resp).await;
        assert_eq!(body["id"], "rp");
        // Both bad-path shapes carry the same client-input token so a client
        // branches uniformly on "that path is not a repository".
        assert_eq!(
            body["error_kind"],
            json!("vcs_not_a_repository"),
            "a {label} repo_path must carry the not-a-repository token (#653)"
        );
    }
}

#[actix_rt::test]
async fn test_web_vcs_jit_commit_mode_nonexistent_repo_path_is_400() {
    // Issue #653 on the jit commit path: a nonexistent `repo_path` supplied
    // for commit scoring must 400, the same as `/vcs`, rather than 500.
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .service(web::resource("/vcs/jit").route(web::post().to(vcs_jit_json))),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/vcs/jit")
        .insert_header(ContentType::json())
        .set_json(json!({
            "id": "jit-rp",
            "repo_path": "/tmp/bca-does-not-exist-652653-jit",
        }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(
        resp.status(),
        StatusCode::BAD_REQUEST,
        "a nonexistent repo_path in jit commit mode must be a 400 (#653)"
    );
    let body: Value = test::read_body_json(resp).await;
    assert_eq!(body["error_kind"], json!("vcs_not_a_repository"));
}

#[actix_rt::test]
async fn vcs_error_response_maps_classification_to_status() {
    // The web boundary delegates to `vcs::Error::is_client_input` (#641):
    // a client-input variant is a 400 with the client-facing body, and an
    // environment/backend variant is a 500 with the generic failure body.
    // Asserting both branches directly pins the HTTP contract without
    // needing to provoke a backend failure through the endpoint.
    let client = vcs_error_response(
        &VcsError::InvalidWindow("banana".to_owned()),
        "id-1".to_owned(),
    );
    assert_eq!(client.status(), StatusCode::BAD_REQUEST);
    // The status and body are a triple: a 400 carries the *specific*
    // `vcs::Error` Display message (not the former kitchen-sink sentence),
    // its `error_kind` machine token, and the echoed id (#631).
    let client_body = actix_web::body::to_bytes(client.into_body()).await.unwrap();
    let client_json: Value = serde_json::from_slice(&client_body).unwrap();
    assert_eq!(
        client_json["error"],
        json!("invalid time window: banana"),
        "the 400 must carry the specific cause, not a kitchen-sink sentence",
    );
    assert_eq!(
        client_json["error_kind"],
        json!("vcs_invalid_window"),
        "the 400 must carry the per-variant machine token (#631)",
    );
    assert_eq!(client_json["id"], json!("id-1"));

    let internal = vcs_error_response(&VcsError::Walk("boom".to_owned()), "id-2".to_owned());
    assert_eq!(internal.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let internal_body = actix_web::body::to_bytes(internal.into_body())
        .await
        .unwrap();
    let internal_json: Value = serde_json::from_slice(&internal_body).unwrap();
    // The environment/backend 500 keeps the generic body and never leaks
    // the real cause, but still carries a machine token.
    assert_eq!(internal_json["error"], json!(VCS_FAILED));
    assert_eq!(internal_json["error_kind"], json!("vcs_internal_error"));
    assert_eq!(internal_json["id"], json!("id-2"));
}

#[actix_rt::test]
async fn vcs_error_kind_maps_each_client_variant_to_a_distinct_token() {
    // Locks the closed #631 token vocabulary: every `is_client_input`
    // variant gets its own distinct, non-internal token. `is_client_input`
    // (#641) owns 400-vs-500; `vcs_error_kind` owns which 400 token.
    //
    // The case list is *derived from the enum*, not hand-written. The
    // hand-written version of this test pinned ten variants and read as a
    // completeness guard while `InvalidAuthorHashKey` — added to
    // `is_client_input` by #956 — collapsed onto `vcs_internal_error` for
    // the whole of its life (#1245). `client_input_samples()` is generated
    // from the same list as `is_client_input`'s arms, so a variant cannot
    // be classified as client input without appearing here.
    use std::collections::HashSet;

    // Expected tokens are spelled as *literals*, not as `error_kind::`
    // constants. The vocabulary is a closed contract in `STABILITY.md`, so
    // a changed constant value has to fail here; the previous version
    // compared each constant against itself and pinned no wire string at
    // all. The `None` arm is the completeness catch: `vcs::Error` is
    // `#[non_exhaustive]`, so this match must carry a wildcard, and a
    // sample reaching it is a client-input variant with no agreed token.
    fn expected_token(error: &VcsError) -> Option<&'static str> {
        match error {
            VcsError::NotARepository(_) => Some("vcs_not_a_repository"),
            VcsError::ResolveRef { .. } => Some("vcs_invalid_revision"),
            VcsError::InvalidBotPattern(_) => Some("vcs_invalid_bot_pattern"),
            VcsError::InvalidWindow(_) => Some("vcs_invalid_window"),
            VcsError::InvalidTimestamp(_) => Some("vcs_invalid_timestamp"),
            VcsError::InvalidFormula(_) => Some("vcs_invalid_formula"),
            VcsError::InvalidFileTypeScope(_) => Some("vcs_invalid_file_type_scope"),
            VcsError::InvalidBusFactorThreshold(_) => Some("vcs_invalid_bus_factor_threshold"),
            VcsError::InvalidAuthorHashKey(_) => Some("vcs_invalid_author_hash_key"),
            VcsError::InvalidTrend(_) => Some("vcs_invalid_trend"),
            VcsError::InvalidDiff(_) => Some("vcs_invalid_diff"),
            _ => None,
        }
    }

    // Every assertion below iterates `samples`, so a sample set that lost
    // an entry satisfies all of them. Pin the size, and pin the #1245
    // subject by name: the count catches any variant leaving the
    // client-input group, the `any` catches this one specifically.
    let samples = VcsError::client_input_samples();
    assert_eq!(
        samples.len(),
        11,
        "the client-input variant set changed size; every entry needs a \
         token in `vcs_error_kind` and a case in `expected_token` above",
    );
    assert!(
        samples
            .iter()
            .any(|error| matches!(error, VcsError::InvalidAuthorHashKey(_))),
        "the #1245 regression subject must stay in the sampled client-input set",
    );

    let mut seen = HashSet::new();
    for error in &samples {
        assert!(
            error.is_client_input(),
            "{error:?} is sampled as client input but classifies as environment",
        );
        let token = vcs_error_kind(error);
        let Some(expected) = expected_token(error) else {
            panic!(
                "client-input variant {error:?} has no agreed error_kind token; \
                    declare it inside `error_kind::tokens!`, map it in `vcs_error_kind`, \
                    and add it to `expected_token` above and to STABILITY.md's token \
                    list (got `{token}`)"
            );
        };
        assert_eq!(token, expected, "wrong token for {error:?}");
        // This test calls `vcs_error_kind` directly, never `json_error`, so
        // the membership `debug_assert!` there does not see these tokens.
        assert!(
            error_kind::ALL.contains(&token),
            "token `{token}` for {error:?} is not declared in `error_kind::tokens!`",
        );
        // Production can no longer reach this — the `assert_eq!` above
        // fires first. It guards the *expectation* table instead: it
        // stops a future maintainer from silencing the `else` panic by
        // writing `Some("vcs_internal_error")` into `expected_token`,
        // which would re-bless the #1245 behaviour as intended.
        assert_ne!(
            token,
            error_kind::VCS_INTERNAL_ERROR,
            "client variant {error:?} must not collapse onto the internal token",
        );
        assert!(
            seen.insert(token),
            "token `{token}` is not distinct across client variants"
        );
    }

    // An environment/backend variant collapses onto the internal token.
    assert!(!VcsError::Walk("boom".to_owned()).is_client_input());
    assert_eq!(
        vcs_error_kind(&VcsError::Walk("boom".to_owned())),
        error_kind::VCS_INTERNAL_ERROR,
    );
}

/// `STABILITY.md` publishes the `error_kind` vocabulary as a closed
/// contract ("The current tokens are: …"), and nothing else enumerates
/// it, so hold that sentence to `error_kind::ALL` in both directions
/// (#1302). It has drifted once already: `not_acceptable` and
/// `serialize_failed` shipped undocumented through `2.0` and `2.1`
/// (#657). A renamed or retired token would drift the other way, leaving
/// an entry that advertises a token the server never sends.
///
/// This reads a published document, not the crate's own source, so it is
/// not the restated-`matches!()` pattern `docs/development/testing.md`
/// bans: the drift is between two artifacts, and neither can enumerate
/// the other.
///
/// Only `STABILITY.md` is gated. The book's REST page names a few tokens
/// as examples ("and so on") and defers the vocabulary to
/// `STABILITY.md`, so it has no complete list to hold to `ALL`.
#[actix_rt::test]
async fn error_kind_vocabulary_matches_stability_md() {
    use std::collections::BTreeSet;

    const MARKER: &str = "The current tokens are:";

    let path = format!("{}/../STABILITY.md", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{path} must be readable from the web crate dir: {e}"));

    // Exactly one marker, so the list cannot be read from a stale copy of
    // the sentence elsewhere in the document.
    assert_eq!(
        text.matches(MARKER).count(),
        1,
        "{path}: expected exactly one {MARKER:?} sentence",
    );
    let (_, after) = text.split_once(MARKER).expect("marker counted above");
    // The list is one sentence and tokens are `snake_case`, so the first
    // `.` ends it. Prose that adds a `.` mid-list ends the read early and
    // fails as missing tokens rather than passing.
    let (list, _) = after
        .split_once('.')
        .expect("the token sentence ends with a period");
    assert_eq!(
        list.matches('`').count() % 2,
        0,
        "{path}: unbalanced backticks in the token list"
    );
    let documented: Vec<&str> = list.split('`').skip(1).step_by(2).collect();
    let documented_set: BTreeSet<&str> = documented.iter().copied().collect();
    assert_eq!(
        documented.len(),
        documented_set.len(),
        "{path}: a token is listed twice: {documented:?}",
    );

    let declared: BTreeSet<&str> = error_kind::ALL.iter().copied().collect();
    let undocumented: Vec<_> = declared.difference(&documented_set).collect();
    assert!(
        undocumented.is_empty(),
        "{path}: error_kind tokens missing from the {MARKER:?} list: {undocumented:?}",
    );
    let stale: Vec<_> = documented_set.difference(&declared).collect();
    assert!(
        stale.is_empty(),
        "{path}: the {MARKER:?} list names tokens the server does not declare: {stale:?}",
    );
}

/// `STABILITY.md` promises each `error_kind` is a stable `snake_case`
/// token naming one distinct cause, so two constants sharing a value
/// would make two causes indistinguishable to a client (#1302).
#[actix_rt::test]
async fn error_kind_tokens_are_distinct_snake_case() {
    let distinct: std::collections::BTreeSet<&str> = error_kind::ALL.iter().copied().collect();
    assert_eq!(
        distinct.len(),
        error_kind::ALL.len(),
        "two error_kind constants share a token: {:?}",
        error_kind::ALL,
    );
    for token in error_kind::ALL {
        assert!(
            !token.is_empty()
                && token
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
            "error_kind `{token}` is not a snake_case token",
        );
    }
}

/// Pins the `json_error` membership check, the half of #1302's guard
/// that covers a token emitted from outside the `tokens!` list.
#[actix_rt::test]
#[cfg(debug_assertions)]
#[should_panic(expected = "is not declared in the `error_kind::tokens!` list")]
async fn json_error_rejects_an_undeclared_error_kind() {
    let _ = json_error(
        StatusCode::BAD_REQUEST,
        "boom",
        "not_a_declared_token",
        String::new(),
    );
}

/// POSTs `payload` to `uri` through the production routing table and
/// returns the response status alongside the decoded JSON body.
///
/// [`post_raw_json`] does almost the same thing and is the better helper
/// when only the body matters; this one keeps the status, because an
/// `error_kind` assertion is only half the contract without it.
async fn post_vcs_json(uri: &str, payload: Value) -> (StatusCode, Value) {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let req = test::TestRequest::post()
        .uri(uri)
        .insert_header(ContentType::json())
        .set_json(&payload)
        .to_request();
    let resp = test::call_service(&app, req).await;
    let status = resp.status();
    (status, test::read_body_json(resp).await)
}

#[actix_rt::test]
async fn vcs_author_hash_key_without_emit_is_400_with_its_own_token() {
    // #1245: the status was always right (`is_client_input` covers
    // `InvalidAuthorHashKey`), but the machine token was
    // `vcs_internal_error` — telling a client its own mistake was a server
    // fault. Assert all three fields: a status-only assertion, which is
    // what the sibling `*_is_400` tests do, is exactly what let this ship.
    //
    // A bare temp dir is enough for all three of these — the handler's
    // `repo_path_must_exist` is a `Path::exists` call and `options_from`
    // rejects the key before any history walk. Drop the validation and
    // the request fails on the missing repository instead, which the
    // `error_kind` assertion still catches, so the real git repository
    // the sibling vcs tests build would buy nothing but four subprocesses.
    let dir = tempfile::tempdir().expect("tempdir");
    let (status, body) = post_vcs_json(
        "/v1/vcs",
        json!({
            "id": "req-ahk",
            "repo_path": dir.path().to_str().unwrap(),
            "author_hash_key": "k",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error_kind"], json!("vcs_invalid_author_hash_key"));
    assert_eq!(
        body["error"],
        json!("invalid author-hash key: author_hash_key requires emit_author_details"),
    );
    assert_eq!(body["id"], json!("req-ahk"));
}

#[actix_rt::test]
async fn vcs_trend_author_hash_key_without_emit_is_400_with_its_own_token() {
    // `/vcs/trend` reaches the same `options_from`, so it carried the same
    // mislabelling (#1245). Distinct `id` and endpoint from the `/vcs`
    // case so a copy-paste that points both tests at one route shows up.
    let dir = tempfile::tempdir().expect("tempdir");
    let (status, body) = post_vcs_json(
        "/v1/vcs/trend",
        json!({
            "id": "req-ahk-trend",
            "repo_path": dir.path().to_str().unwrap(),
            "author_hash_key": "k",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error_kind"], json!("vcs_invalid_author_hash_key"));
    assert_eq!(
        body["error"],
        json!("invalid author-hash key: author_hash_key requires emit_author_details"),
    );
    assert_eq!(body["id"], json!("req-ahk-trend"));
}

#[actix_rt::test]
async fn vcs_empty_author_hash_key_is_400_with_its_own_token() {
    // The second trigger: `AuthorHashKey::new` rejects an empty key even
    // when `emit_author_details` is set (an unset environment variable
    // expanding to `""`, #956). It reaches `InvalidAuthorHashKey` down a
    // different path in `options_from`, and its prose differs from the
    // requires-emit case above — so the two cannot pass for each other.
    let dir = tempfile::tempdir().expect("tempdir");
    let (status, body) = post_vcs_json(
        "/v1/vcs",
        json!({
            "id": "req-ahk-empty",
            "repo_path": dir.path().to_str().unwrap(),
            "emit_author_details": true,
            "author_hash_key": "",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error_kind"], json!("vcs_invalid_author_hash_key"));
    assert_eq!(
        body["error"],
        json!("invalid author-hash key: the key is empty"),
    );
    assert_eq!(body["id"], json!("req-ahk-empty"));
}

#[actix_rt::test]
async fn test_web_vcs_outside_repo_is_400() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .service(web::resource("/vcs").route(web::post().to(vcs_json))),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/vcs")
        .insert_header(ContentType::json())
        .set_json(json!({ "id": "req-2", "repo_path": dir.path().to_str().unwrap() }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[actix_rt::test]
async fn test_web_vcs_wrong_content_type_yields_415() {
    // `/vcs` must carry the same per-resource fallback as the other POST
    // endpoints (#515): a wrong Content-Type is a diagnostic 415, not a
    // bodyless app-level 404.
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/v1/vcs")
        .insert_header(("content-type", "text/plain"))
        .set_payload("not json")
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(
        resp.status(),
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        "/vcs wrong Content-Type must be a 415, not a 404"
    );
}

#[actix_rt::test]
async fn test_web_vcs_wrong_method_yields_405() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let req = test::TestRequest::get().uri("/v1/vcs").to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(
        resp.status(),
        StatusCode::METHOD_NOT_ALLOWED,
        "GET /vcs must be a 405, not a 404"
    );
    // The body proves the response came from our guarded_post_fallback
    // (which names the accepted method), not actix's built-in 405 — i.e.
    // the per-resource default_service is actually wired.
    let body = test::read_body(resp).await;
    assert!(
        String::from_utf8_lossy(&body).contains("POST"),
        "405 body should name the accepted method"
    );
}

/// Build a deterministic two-commit git repo for the `/vcs/trend` tests:
/// `early.rs` at `now − 300d`, `late.rs` added at `now − 100d`. Returns
/// the tempdir (auto-removed on drop).
fn build_trend_repo() -> tempfile::TempDir {
    build_trend_repo_with_env(&[])
}

/// [`build_trend_repo`] with extra environment on every `git`, so a
/// test can point the fixture at a hostile host configuration and check
/// it is not read.
fn build_trend_repo_with_env(env: &[(&str, &str)]) -> tempfile::TempDir {
    const FIXED_NOW: i64 = 1_700_000_000;
    const DAY: i64 = 86_400;

    let dir = tempfile::tempdir().expect("tempdir");
    let run = |args: &[&str], date: Option<i64>| {
        let mut cmd = fixture_git();
        cmd.args(args).current_dir(dir.path());
        cmd.envs(env.iter().copied());
        cmd.envs(isolated_git_env());
        if let Some(secs) = date {
            let d = format!("@{secs} +0000");
            cmd.envs([
                ("GIT_AUTHOR_NAME", "Ada"),
                ("GIT_AUTHOR_EMAIL", "ada@example.com"),
                ("GIT_AUTHOR_DATE", d.as_str()),
                ("GIT_COMMITTER_NAME", "Ada"),
                ("GIT_COMMITTER_EMAIL", "ada@example.com"),
                ("GIT_COMMITTER_DATE", d.as_str()),
            ]);
        }
        assert!(cmd.status().expect("spawn git").success(), "git {args:?}");
    };
    run(&["init", "-q", "-b", "main"], None);
    run(&["config", "commit.gpgsign", "false"], None);
    std::fs::write(dir.path().join("early.rs"), "fn a() {}\n").expect("write");
    run(&["add", "-A"], None);
    run(
        &["commit", "-q", "--no-verify", "-m", "early"],
        Some(FIXED_NOW - 300 * DAY),
    );
    std::fs::write(dir.path().join("late.rs"), "fn b() {}\n").expect("write");
    run(&["add", "-A"], None);
    run(
        &["commit", "-q", "--no-verify", "-m", "late"],
        Some(FIXED_NOW - 100 * DAY),
    );
    dir
}

/// The `/vcs/trend` fixture's `git` must not read the host's
/// configuration, and must not let a caller's environment switch it
/// back on (#1771). See
/// [`build_temp_repo_ignores_the_hosts_global_and_system_config`] for
/// what discriminates and what the closing assertion pins.
#[actix_rt::test]
async fn build_trend_repo_ignores_the_hosts_global_and_system_config() {
    let host = HostileGitHost::new();
    let repo = build_trend_repo_with_env(&host.env());
    assert_no_user_name(repo.path(), &host.env());
    assert_eq!(
        git_head(repo.path(), "%an %D", &host.env()),
        "Ada HEAD -> main"
    );
}

#[actix_rt::test]
async fn test_web_vcs_trend_json_shape() {
    let repo = build_trend_repo();
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let payload = json!({
        "id": "trend-1",
        "repo_path": repo.path().to_str().unwrap(),
        "as_of": "@1700000000",
        "points": 3,
        "span": "300d",
    });
    let req = test::TestRequest::post()
        .uri("/v1/vcs/trend")
        .insert_header(ContentType::json())
        .set_json(&payload)
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);

    let body: Value = test::read_body_json(resp).await;
    assert_eq!(body["id"], "trend-1");
    assert_eq!(body["trend_schema_version"], 1);
    assert_eq!(body["as_of_points"].as_array().unwrap().len(), 3);
    // late.rs is absent at the oldest point (it was added later).
    let late = body["files"]["late.rs"].as_array().expect("late.rs series");
    assert!(late[0].is_null(), "late.rs is null at the oldest point");
    assert!(late[2].is_object(), "late.rs present at the newest point");
}

#[actix_rt::test]
async fn test_web_vcs_trend_too_few_points_is_400() {
    let repo = build_trend_repo();
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let payload = json!({
        "id": "trend-bad",
        "repo_path": repo.path().to_str().unwrap(),
        "points": 1,
        "span": "300d",
    });
    let req = test::TestRequest::post()
        .uri("/v1/vcs/trend")
        .insert_header(ContentType::json())
        .set_json(&payload)
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(
        resp.status(),
        StatusCode::BAD_REQUEST,
        "a sub-minimum point count is a client error"
    );
}

/// #636: omitting `points` now succeeds with the CLI default of 12 (it
/// was formerly hard-required and 400'd when absent).
#[actix_rt::test]
async fn test_web_vcs_trend_points_defaults_to_twelve() {
    let repo = build_trend_repo();
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    // No `points` key — must default to 12, not 400.
    let payload = json!({
        "id": "trend-default",
        "repo_path": repo.path().to_str().unwrap(),
        "as_of": "@1700000000",
        "span": "300d",
    });
    let req = test::TestRequest::post()
        .uri("/v1/vcs/trend")
        .insert_header(ContentType::json())
        .set_json(&payload)
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "an omitted `points` must default to 12, not 400 (#636)"
    );
    let body: Value = test::read_body_json(resp).await;
    assert_eq!(
        body["as_of_points"].as_array().unwrap().len(),
        12,
        "the default point count is the CLI's 12 (#636)"
    );
}

/// #961: `/vcs/trend` does not use the persistent cache, so the shared
/// `/vcs` cache knobs are not part of its payload. Sending `cache_dir` (or
/// `no_cache`) must 400 naming the offender — not silently accept a value
/// that could never affect execution, as the endpoint used to.
#[actix_rt::test]
async fn test_web_vcs_trend_rejects_cache_knobs() {
    let repo = build_trend_repo();
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    for (field, value) in [("cache_dir", json!("/tmp/bca")), ("no_cache", json!(true))] {
        let payload = json!({
            "id": "trend-cache",
            "repo_path": repo.path().to_str().unwrap(),
            "points": 3,
            "span": "300d",
            field: value,
        });
        let req = test::TestRequest::post()
            .uri("/v1/vcs/trend")
            .insert_header(ContentType::json())
            .set_json(&payload)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "a `{field}` knob trend cannot honor must 400, not be silently ignored (#961)"
        );
        let parsed: Value = serde_json::from_slice(&test::read_body(resp).await).unwrap();
        assert_eq!(parsed["error_kind"], json!("unknown_field"));
        assert!(
            parsed["error"].as_str().is_some_and(|e| e.contains(field)),
            "the 400 must name the rejected `{field}`, got: {parsed}"
        );
    }
}

// --- POST /vcs/jit (issues #331 / #580) ----------------------------------

#[actix_rt::test]
async fn test_web_vcs_jit_commit_happy_path() {
    use std::collections::{BTreeMap, BTreeSet};

    let repo = build_temp_repo();
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/v1/vcs/jit")
        .insert_header(ContentType::json())
        .set_json(json!({
            "id": "jit-1",
            "repo_path": repo.path().to_str().unwrap(),
            "commit": "HEAD",
        }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = test::read_body_json(resp).await;
    assert_eq!(body["id"], "jit-1");
    assert_eq!(body["jit_schema_version"], 3);
    // Commit-mode reports carry the `source` discriminator (#642) the docs
    // promise, so clients branch on it rather than on key-absence.
    assert_eq!(body["source"], "commit");
    // A full commit report carries the score + every feature group.
    assert!(body["risk_score"].is_number());
    assert!(body["commit"]["id"].is_string());
    // Pin each feature group's field set: `is_object()` alone is satisfied
    // by an empty `{}` (#1290).
    let features: BTreeMap<&str, BTreeSet<&str>> = body["features"]
        .as_object()
        .expect("features is an object")
        .iter()
        .map(|(group, fields)| {
            let fields = fields.as_object().expect("feature group is an object");
            (group.as_str(), fields.keys().map(String::as_str).collect())
        })
        .collect();
    assert_eq!(
        features,
        BTreeMap::from([
            (
                "size",
                BTreeSet::from(["lines_added", "lines_deleted", "files_touched", "hunks"]),
            ),
            (
                "diffusion",
                BTreeSet::from(["subsystems", "directories", "entropy"]),
            ),
            (
                "history",
                BTreeSet::from([
                    "prior_changes",
                    "prior_distinct_authors",
                    "prior_bug_fix_commits",
                    "prior_security_fix_commits",
                    "file_risk_max",
                    "file_risk_mean",
                    "new_files",
                ]),
            ),
            (
                "experience",
                BTreeSet::from(["author_prior_commits", "author_recent_commits"]),
            ),
        ]),
        "commit-mode feature groups and their fields"
    );
}

#[actix_rt::test]
async fn test_web_vcs_jit_diff_mode_partial_report() {
    use std::collections::BTreeSet;

    // A bare diff in the request body (issue #580): no repo needed. The
    // response is the partial report — `source: "diff"`, a `partial_risk_score`,
    // and NO history / experience / purpose / risk_score keys.
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let diff = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,1 +1,3 @@\n keep\n+one\n+two\n";
    let req = test::TestRequest::post()
        .uri("/v1/vcs/jit")
        .insert_header(ContentType::json())
        .set_json(json!({ "id": "jit-diff", "diff": diff }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = test::read_body_json(resp).await;
    assert_eq!(body["id"], "jit-diff");
    assert_eq!(body["source"], "diff");
    assert!(body["partial_risk_score"].is_number());
    assert_eq!(body["size"]["lines_added"], 2);
    let obj = body.as_object().expect("object");
    // `partial_score` is the pre-#591 name for `partial_risk_score`; listing
    // it pins the rename so a serializer emitting both keys fails here.
    for absent in [
        "history",
        "experience",
        "purpose",
        "commit",
        "risk_score",
        "partial_score",
    ] {
        assert!(
            !obj.contains_key(absent),
            "diff report must omit `{absent}`"
        );
    }
    // The loop above sees only the top level; a zero-valued group would
    // sit one level down, in `contributions`. Pin the key set so a group
    // added to the diff path fails here (#1290).
    let contributions: BTreeSet<&str> = body["contributions"]
        .as_object()
        .expect("contributions is an object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        contributions,
        BTreeSet::from(["size", "diffusion"]),
        "diff contributions carry only the computable groups"
    );
}

#[actix_rt::test]
async fn test_web_vcs_jit_malformed_diff_is_400() {
    // The load-bearing regression (project memory / #515-style): a malformed
    // diff is a client mistake. The new `InvalidDiff` variant MUST map to
    // 400, not the catch-all 500, or it would fall through.
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/v1/vcs/jit")
        .insert_header(ContentType::json())
        .set_json(json!({
            "id": "jit-bad",
            "diff": "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ garbage @@\n",
        }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(
        resp.status(),
        StatusCode::BAD_REQUEST,
        "a malformed diff must be a 400, not a 500"
    );
    let body: Value = test::read_body_json(resp).await;
    // The body must name the problem (so a 400 is actionable, not opaque).
    assert_eq!(body["id"], "jit-bad");
    // Pin the machine token (#631): a malformed diff routes through the
    // specific `vcs_invalid_diff` cause, not the former kitchen-sink
    // bad-request string. The human `error` carries the specific
    // `vcs::Error::InvalidDiff` Display prefix.
    assert_eq!(
        body["error_kind"],
        json!("vcs_invalid_diff"),
        "the 400 must carry the per-variant machine token for a bad diff (#631)"
    );
    assert!(
        body["error"]
            .as_str()
            .is_some_and(|e| e.starts_with("invalid unified diff:")),
        "the 400 must carry the specific diff-parse cause, got: {body}",
    );
}

#[actix_rt::test]
async fn test_web_vcs_jit_garbage_diff_is_400_not_zero_score() {
    // Issue #652: non-diff garbage in the `diff` field must be rejected with
    // a 400, NOT silently scored as a confident `partial_risk_score: 0.0`.
    // A 0.0 ("zero risk") on a risk-*gating* endpoint is the most dangerous
    // failure mode — a CI step feeding the wrong field would be told the
    // change is safe. The library `parse_unified_diff` accepts arbitrary
    // non-diff text as an empty diff, so the web layer must reject the
    // non-empty-but-zero-files case.
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/v1/vcs/jit")
        .insert_header(ContentType::json())
        .set_json(json!({ "id": "jit-garbage", "diff": "not a diff" }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(
        resp.status(),
        StatusCode::BAD_REQUEST,
        "non-diff garbage must be a 400, not a 200 with a 0.0 score"
    );
    let body: Value = test::read_body_json(resp).await;
    assert_eq!(body["id"], "jit-garbage");
    // The 400 must name the cause as a bad diff (#631), the same token a
    // structurally-malformed diff carries, so a client branches on it
    // uniformly.
    assert_eq!(
        body["error_kind"],
        json!("vcs_invalid_diff"),
        "garbage diff must carry the bad-diff machine token (#652)"
    );
    // The score must NOT have leaked through: the response is an error body,
    // not a partial report.
    assert!(
        body.get("partial_risk_score").is_none(),
        "a rejected garbage diff must not carry a score: {body}"
    );
}

#[actix_rt::test]
async fn test_web_vcs_jit_empty_diff_is_valid_zero_score() {
    // Issue #652 boundary: an empty (or whitespace-only) diff legitimately
    // means "no changes" = zero risk, so it stays a valid 200 with a 0.0
    // score. Only non-empty, non-whitespace input that parses to zero files
    // is rejected. A CI step that computed an empty diff must still get the
    // zero-risk answer rather than a spurious 400.
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    for (label, diff) in [("empty", ""), ("whitespace", "   \n\t  \n")] {
        let req = test::TestRequest::post()
            .uri("/v1/vcs/jit")
            .insert_header(ContentType::json())
            .set_json(json!({ "id": "jit-empty", "diff": diff }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "an {label} diff must stay a valid 200 (no changes = zero risk)"
        );
        let body: Value = test::read_body_json(resp).await;
        assert_eq!(body["source"], "diff");
        assert_eq!(
            body["size"]["files_touched"], 0,
            "an {label} diff touches no files"
        );
        assert_eq!(
            body["partial_risk_score"], 0.0,
            "an {label} diff scores a valid 0.0"
        );
    }
}

#[actix_rt::test]
async fn test_web_vcs_jit_missing_repo_path_is_400() {
    // Commit mode with no repo_path is a client mistake (no repository to
    // score), surfaced as the not-a-repository 400.
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/v1/vcs/jit")
        .insert_header(ContentType::json())
        .set_json(json!({ "id": "jit-norepo" }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[actix_rt::test]
async fn test_web_vcs_jit_diff_with_commit_mode_field_is_400() {
    // Issue #632: a payload that combines `diff` with any commit-mode field
    // must be rejected with a 400 naming the conflict, not silently scored
    // as a diff (which would answer a different, non-comparable question).
    // Each case pairs `diff` with one conflicting field to prove every
    // commit-mode field trips the guard.
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let diff = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,1 +1,3 @@\n keep\n+one\n+two\n";
    let conflicting = [
        json!({ "id": "c", "diff": diff, "repo_path": "/tmp/whatever" }),
        json!({ "id": "c", "diff": diff, "commit": "HEAD" }),
        json!({ "id": "c", "diff": diff, "repo_path": "/tmp/whatever", "commit": "HEAD" }),
        json!({ "id": "c", "diff": diff, "long_window": "6mo" }),
        json!({ "id": "c", "diff": diff, "recent_window": "30d" }),
        json!({ "id": "c", "diff": diff, "full_history": true }),
        json!({ "id": "c", "diff": diff, "include_merges": true }),
        json!({ "id": "c", "diff": diff, "follow_renames": false }),
        json!({ "id": "c", "diff": diff, "as_of": "2024-01-01T00:00:00Z" }),
    ];
    for payload in conflicting {
        let req = test::TestRequest::post()
            .uri("/v1/vcs/jit")
            .insert_header(ContentType::json())
            .set_json(&payload)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "combining diff with a commit-mode field must be a 400: {payload}"
        );
        let body: Value = test::read_body_json(resp).await;
        // The {error, id} body shape must hold: id echoed, error pins the
        // exact conflict message naming the fields (so the 400 is actionable
        // and not some unrelated 400 that merely mentions "diff").
        assert_eq!(body["id"], "c", "the correlation id must be echoed back");
        assert_eq!(
            body["error"].as_str(),
            Some(crate::web::vcs::VCS_JIT_MODE_CONFLICT),
            "the 400 body must pin the mode-conflict message: {payload}"
        );
    }
}

#[actix_rt::test]
async fn test_web_vcs_jit_wrong_method_yields_405() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let req = test::TestRequest::get().uri("/v1/vcs/jit").to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(
        resp.status(),
        StatusCode::METHOD_NOT_ALLOWED,
        "GET /vcs/jit must be a 405, not a 404"
    );
    // The 405 and the 415 come from the same method-branching fallback, so
    // a swap of the two branches would still yield the right status. Assert
    // the body names the accepted method (POST) — mirroring the sibling
    // `/vcs` method test — so the branches can't be silently transposed.
    let body = test::read_body(resp).await;
    assert!(
        String::from_utf8_lossy(&body).contains("POST"),
        "405 body should name the accepted method"
    );
}

#[actix_rt::test]
async fn test_web_vcs_jit_wrong_content_type_yields_415() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/v1/vcs/jit")
        .insert_header((http::header::CONTENT_TYPE, "text/plain"))
        .set_payload("not json")
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(
        resp.status(),
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        "/vcs/jit wrong Content-Type must be a 415, not a 404"
    );
}

// --- Extractor / body-limit error paths must also return `{error, id}` ---
//
// Regression coverage for #639: actix extractor failures (malformed JSON,
// missing field, missing query param) and body-size rejections (413 on
// both the JSON and octet-stream paths) previously bypassed the published
// `{error, id}` JSON contract by emitting actix's default `text/plain` /
// HTML bodies. (The transport-read-error arm of `BodyError` shares the
// same `{error, id}` plumbing but has no in-harness reproduction — the
// test client can't sever a stream mid-body.) Each test below builds the
// app via
// the production `configure_routes`, so it exercises the real
// `JsonConfig` / `QueryConfig` error handlers, and asserts the response is
// `application/json` carrying a parseable `{error, id}` shape.

/// Asserts the response status is `expected`, its `Content-Type` is
/// `application/json`, and its body parses as `{error, id}` with a
/// non-empty `error` and the given `id`. The serde-derived `error`
/// message is returned for callers that want to assert on its content.
async fn assert_extractor_json_error(
    resp: actix_web::dev::ServiceResponse,
    expected: StatusCode,
    expected_id: &str,
) -> String {
    assert_eq!(resp.status(), expected);
    assert_eq!(
        resp.headers().get(http::header::CONTENT_TYPE).unwrap(),
        "application/json",
        "extractor error must be application/json, not actix's default plaintext"
    );
    let body = test::read_body(resp).await;
    assert_uniform_error_body(&body, expected_id);
    let parsed: Value = serde_json::from_slice(&body).unwrap();
    parsed["error"].as_str().unwrap().to_string()
}

#[actix_rt::test]
async fn test_web_malformed_json_body_yields_400_json() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/v1/ast")
        .insert_header(("content-type", "application/json"))
        // Syntactically invalid JSON: a bare opening brace.
        .set_payload("{")
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_extractor_json_error(resp, StatusCode::BAD_REQUEST, "").await;
}

#[actix_rt::test]
async fn test_web_missing_json_field_yields_400_json() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    // Valid JSON, but omits the required `file_name` field, so serde's
    // "missing field" error fires inside the extractor.
    let req = test::TestRequest::post()
        .uri("/v1/ast")
        .insert_header(("content-type", "application/json"))
        .set_payload(r#"{"id":"x","code":"int x;","comment":false,"span":true}"#)
        .to_request();

    let resp = test::call_service(&app, req).await;
    let msg = assert_extractor_json_error(resp, StatusCode::BAD_REQUEST, "").await;
    // serde's precise message is preserved as the `error` value.
    assert!(
        msg.contains("file_name"),
        "400 body should preserve serde's message naming the missing field: {msg}"
    );
}

#[actix_rt::test]
async fn test_web_missing_query_param_yields_400_json() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    // The octet-stream `/comment` endpoint requires the `file_name` query
    // param. Omitting it makes the `Query<WebCommentInfo>` extractor fail.
    let req = test::TestRequest::post()
        .uri("/v1/comment")
        .insert_header(ContentType::octet_stream())
        .set_payload("int x;")
        .to_request();

    let resp = test::call_service(&app, req).await;
    let msg = assert_extractor_json_error(resp, StatusCode::BAD_REQUEST, "").await;
    assert!(
        msg.contains("file_name"),
        "400 body should preserve serde's message naming the missing query param: {msg}"
    );
}

#[actix_rt::test]
async fn test_web_json_payload_too_large_yields_413_json() {
    // A small JSON limit with the production error handler attached, so the
    // 413 path is exercised without allocating megabytes.
    const TINY_LIMIT: usize = 64;
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .app_data(
                web::JsonConfig::default()
                    .limit(TINY_LIMIT)
                    .error_handler(json_error_handler),
            )
            .service(
                web::resource("/ast")
                    .guard(guard::Header("content-type", "application/json"))
                    .route(web::post().to(ast_parser)),
            ),
    )
    .await;
    let oversized = "a".repeat(TINY_LIMIT * 4);
    let req = test::TestRequest::post()
        .uri("/ast")
        .insert_header(("content-type", "application/json"))
        .set_payload(format!(
            r#"{{"id":"x","file_name":"foo.c","code":"{oversized}","comment":false,"span":true}}"#
        ))
        .to_request();

    let resp = test::call_service(&app, req).await;
    assert_extractor_json_error(resp, StatusCode::PAYLOAD_TOO_LARGE, "").await;
}

#[actix_rt::test]
async fn test_web_octet_payload_too_large_yields_413_json() {
    // The octet-stream 413 (enforced in `get_code`) must share the JSON
    // body shape with the JSON 413 above (#639 unifies the two formerly
    // divergent 413 bodies).
    const OCTET_LIMIT: usize = 16;
    let app = test::init_service(
        App::new()
            .app_data(test_config_with_body_limit(OCTET_LIMIT))
            .service(
                web::resource("/comment")
                    .guard(guard::Header("content-type", "application/octet-stream"))
                    .route(web::post().to(comment_removal_plain)),
            ),
    )
    .await;
    let oversized = "a".repeat(OCTET_LIMIT + 1);
    let req = test::TestRequest::post()
        .uri("/comment?file_name=foo.c")
        .insert_header(ContentType::octet_stream())
        .set_payload(oversized)
        .to_request();

    let resp = test::call_service(&app, req).await;
    let msg = assert_extractor_json_error(resp, StatusCode::PAYLOAD_TOO_LARGE, "").await;
    assert_eq!(msg, PAYLOAD_TOO_LARGE);
}

/// Posts `code` (Rust) to the JSON `/metrics` endpoint and returns the
/// parsed response body. Shared by the issue #640 EOL-parity tests below.
async fn metrics_for_rust_source(code: &str) -> Value {
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/metrics")
                .guard(guard::Header("content-type", "application/json"))
                .route(web::post().to(metrics_json)),
        ),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/metrics")
        .set_json(WebMetricsPayload {
            id: "640".to_string(),
            file_name: "test.rs".to_string(),
            code: code.to_string(),
            scope: Scope::Full,
        })
        .to_request();
    test::call_and_read_body_json(&app, req).await
}

#[actix_rt::test]
async fn test_web_metrics_unterminated_buffer_matches_cli() {
    // Issue #640: an editor buffer lacking a final newline used to report
    // `end_line: 0` and `sloc: 0` over the wire (the unit space ended before
    // its own child function) while the CLI reported `end_line: 1, sloc: 1`
    // on the same bytes via `read_file_with_eol`. The web handler now
    // normalises the buffer, so both surfaces agree.
    let res = metrics_for_rust_source("fn f(){}").await;
    let unit = &res["root"];
    assert_eq!(
        unit["end_line"], 1,
        "unit space must not end before its child"
    );
    assert_eq!(
        unit["metrics"]["loc"]["sloc"], 1.0,
        "sloc must be 1, not the pre-#640 0",
    );
}

#[actix_rt::test]
async fn test_web_metrics_eol_variants_match_terminated_lf() {
    // The canonical LF-terminated buffer is the reference; CRLF, lone-CR,
    // and missing-trailing-newline variants of the same content must all
    // normalise to the identical metric JSON (issue #640).
    let reference = metrics_for_rust_source("fn f(){}\n").await;
    for variant in ["fn f(){}", "fn f(){}\r\n", "fn f(){}\r"] {
        let got = metrics_for_rust_source(variant).await;
        assert_eq!(
            got, reference,
            "EOL variant {variant:?} must report the same metrics as the LF-terminated buffer",
        );
    }
}

#[actix_rt::test]
async fn test_web_comment_plain_preserves_crlf_unnormalised() {
    // The comment endpoints are deliberately exempt from #640 normalisation:
    // they return the comment-stripped source bytes to the caller, not a
    // derived metric. Applying `normalize_eol` here would append a trailing
    // `\n` the client never sent, mutating round-tripped content. This test
    // pins that the stripped output is NOT trailing-newline-padded — if the
    // comment path were folded into the normalisation, this assertion fails.
    let app = test::init_service(
        App::new().app_data(test_config()).service(
            web::resource("/comment")
                .guard(guard::Header("content-type", "application/octet-stream"))
                .route(web::post().to(comment_removal_plain)),
        ),
    )
    .await;
    // A real comment forces non-empty stripped output (the "no comments"
    // outcome is the empty body, #558); the surviving code carries no final
    // newline, which `normalize_eol` would otherwise add.
    let source = "int a = 1; // c\r\nint b = 2;";
    let req = test::TestRequest::post()
        .uri("/comment?file_name=foo.c")
        .insert_header(ContentType::octet_stream())
        .set_payload(source)
        .to_request();
    let body = test::call_and_read_body(&app, req).await;
    let body = String::from_utf8(body.to_vec()).expect("stripped output is valid UTF-8");
    assert!(
        !body.ends_with('\n'),
        "comment removal must not append a trailing newline, got {body:?}",
    );
}

// Issue #645: `id`, `comment`, and `span` are optional on the JSON
// request payloads. Omitting a defaulted field must succeed and produce
// the exact same response as sending its default explicitly — the
// previous behaviour was a needless `400 missing field`. Each test
// builds the app via the production `configure_routes` so it exercises
// the real `JsonConfig` extractor, then asserts the omit-field response
// equals the explicit-default response byte-for-byte.

/// POSTs `raw_json` to `uri` as `application/json` through the production
/// routing table and returns the parsed JSON response body.
async fn post_raw_json(uri: &str, raw_json: &str) -> Value {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let req = test::TestRequest::post()
        .uri(uri)
        .insert_header(("content-type", "application/json"))
        .set_payload(raw_json.to_string())
        .to_request();
    test::call_and_read_body_json(&app, req).await
}

#[actix_rt::test]
async fn test_web_ast_defaults_omitted_fields() {
    // Omitting `id`, `comment`, and `span` must match the explicit
    // `id: ""`, `comment: false`, `span: false` request (the `bool`
    // defaults and the empty-id "no correlation id" sentinel).
    let omitted = post_raw_json("/v1/ast", r#"{"file_name":"foo.c","code":"int x = 1;"}"#).await;
    let explicit = post_raw_json(
        "/v1/ast",
        r#"{"id":"","file_name":"foo.c","code":"int x = 1;","comment":false,"span":false}"#,
    )
    .await;
    assert_eq!(
        omitted, explicit,
        "omitting id/comment/span must equal the explicit-default request",
    );
    // The defaulted `id` echoes back empty, and `span: false` drops node
    // span objects — confirm the defaults actually took effect rather
    // than the two requests merely matching some other shape.
    assert_eq!(omitted["id"], json!(""));
    assert_eq!(omitted["root"]["type"], json!("translation_unit"));
    assert_eq!(
        omitted["root"]["span"],
        json!(null),
        "span: false must null out the span objects on the AST nodes",
    );
}

#[actix_rt::test]
async fn test_web_metrics_defaults_omitted_id() {
    let omitted = post_raw_json(
        "/v1/metrics",
        r#"{"file_name":"foo.c","code":"int x = 1;"}"#,
    )
    .await;
    let explicit = post_raw_json(
        "/v1/metrics",
        r#"{"id":"","file_name":"foo.c","code":"int x = 1;"}"#,
    )
    .await;
    assert_eq!(
        omitted, explicit,
        "omitting id must equal the explicit empty-id request",
    );
    assert_eq!(omitted["id"], json!(""));
}

#[actix_rt::test]
async fn test_web_comment_defaults_omitted_id() {
    let omitted = post_raw_json(
        "/v1/comment",
        r#"{"file_name":"foo.c","code":"int x = 1; // hi"}"#,
    )
    .await;
    let explicit = post_raw_json(
        "/v1/comment",
        r#"{"id":"","file_name":"foo.c","code":"int x = 1; // hi"}"#,
    )
    .await;
    assert_eq!(
        omitted, explicit,
        "omitting id must equal the explicit empty-id request",
    );
    assert_eq!(omitted["id"], json!(""));
}

#[actix_rt::test]
async fn test_web_function_defaults_omitted_id() {
    let omitted = post_raw_json(
        "/v1/function",
        r#"{"file_name":"foo.rs","code":"fn f(){}\n"}"#,
    )
    .await;
    let explicit = post_raw_json(
        "/v1/function",
        r#"{"id":"","file_name":"foo.rs","code":"fn f(){}\n"}"#,
    )
    .await;
    assert_eq!(
        omitted, explicit,
        "omitting id must equal the explicit empty-id request",
    );
    assert_eq!(omitted["id"], json!(""));
}

// ---------------------------------------------------------------------------
// Accept-header content negotiation (#657).
//
// These tests drive the production `configure_routes` router so they
// exercise the real handlers and the shared `negotiated_ok` path, asserting
// that each endpoint honours `Accept` for JSON / YAML / CBOR, defaults to
// JSON when `Accept` is absent or a wildcard, and answers `406` (through the
// uniform `{error, error_kind, id}` envelope) for an unsupported type.

/// A minimal Python metrics request body, reused across the negotiation
/// tests. Python is cheap to parse and produces a small space tree.
fn metrics_request_body() -> serde_json::Value {
    json!({
        "id": "neg-657",
        "file_name": "neg.py",
        "code": "def foo():\n    pass\n",
    })
}

/// Builds a `POST /v1/metrics` request, optionally setting `Accept`.
fn metrics_request(accept: Option<&str>) -> test::TestRequest {
    let mut builder = test::TestRequest::post()
        .uri("/v1/metrics")
        .insert_header(("content-type", "application/json"));
    if let Some(accept) = accept {
        builder = builder.insert_header(("accept", accept));
    }
    builder.set_payload(metrics_request_body().to_string())
}

/// The `Content-Type` of a finished response as a borrowed `&str`; an absent
/// or non-UTF-8 value yields the empty string so the assertion fails loudly.
fn content_type(resp: &actix_web::dev::ServiceResponse) -> &str {
    resp.headers()
        .get(http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
}

#[actix_rt::test]
async fn test_web_metrics_absent_accept_defaults_to_json() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let resp = test::call_service(&app, metrics_request(None).to_request()).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(content_type(&resp), "application/json");
    let body = test::read_body(resp).await;
    let parsed: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(parsed["id"], json!("neg-657"));
    assert_eq!(parsed["language"], json!("python"));
}

#[actix_rt::test]
async fn test_web_metrics_wildcard_accept_is_json() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let resp = test::call_service(&app, metrics_request(Some("*/*")).to_request()).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(content_type(&resp), "application/json");
}

#[actix_rt::test]
async fn test_web_metrics_explicit_json_accept() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let resp =
        test::call_service(&app, metrics_request(Some("application/json")).to_request()).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(content_type(&resp), "application/json");
}

#[actix_rt::test]
async fn test_web_metrics_yaml_accept_emits_yaml() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let resp =
        test::call_service(&app, metrics_request(Some("application/yaml")).to_request()).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(content_type(&resp), "application/yaml");
    let body = test::read_body(resp).await;
    // The body must parse as YAML and carry the same fields the JSON body
    // would, proving the response is genuinely YAML and not JSON mislabelled.
    let parsed: Value = serde_saphyr::from_slice(&body).unwrap();
    assert_eq!(parsed["id"], Value::from("neg-657"));
    assert_eq!(parsed["language"], Value::from("python"));
    // YAML is a JSON superset, so a successful YAML parse alone does not rule
    // out a JSON body mislabelled as YAML. serde_saphyr emits this nested map
    // in block style (`id: neg-657\n...`), which is not valid JSON — so a
    // failed JSON parse is positive proof the bytes are real YAML.
    assert!(
        serde_json::from_slice::<Value>(&body).is_err(),
        "YAML body must not also be valid JSON (would mean JSON mislabelled)",
    );
}

#[actix_rt::test]
async fn test_web_metrics_cbor_accept_emits_cbor() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let resp =
        test::call_service(&app, metrics_request(Some("application/cbor")).to_request()).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(content_type(&resp), "application/cbor");
    let body = test::read_body(resp).await;
    // The body must decode as CBOR (binary, not text) and round-trip to a map.
    let parsed: ciborium::Value = ciborium::from_reader(body.as_ref()).unwrap();
    assert!(parsed.is_map(), "CBOR body must be a map, got {parsed:?}");
}

#[actix_rt::test]
async fn test_web_metrics_yaml_matches_json_payload() {
    // Cross-format parity: the YAML body and the JSON body must carry the
    // same data for the same input, differing only in serialization.
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let json_resp =
        test::call_service(&app, metrics_request(Some("application/json")).to_request()).await;
    let json_body = test::read_body(json_resp).await;
    let json: Value = serde_json::from_slice(&json_body).unwrap();

    let yaml_resp =
        test::call_service(&app, metrics_request(Some("application/yaml")).to_request()).await;
    let yaml_body = test::read_body(yaml_resp).await;
    let yaml: Value = serde_saphyr::from_slice(&yaml_body).unwrap();
    assert_eq!(json, yaml);
}

#[actix_rt::test]
async fn test_web_metrics_unsupported_accept_is_406() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let resp =
        test::call_service(&app, metrics_request(Some("application/xml")).to_request()).await;
    assert_eq!(resp.status(), StatusCode::NOT_ACCEPTABLE);
    // The 406 carries the uniform error envelope, not a bare body.
    assert_eq!(content_type(&resp), "application/json");
    let body = test::read_body(resp).await;
    let parsed: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(parsed["error_kind"], json!("not_acceptable"));
    assert_eq!(parsed["id"], json!("neg-657"));
    // The human message lists the supported media types so a client can
    // self-correct without scraping the docs.
    let message = parsed["error"].as_str().unwrap();
    assert!(message.contains("application/yaml"), "got {message:?}");
    assert!(message.contains("application/cbor"), "got {message:?}");
}

#[actix_rt::test]
async fn test_web_metrics_q_weight_selects_yaml() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let resp = test::call_service(
        &app,
        metrics_request(Some("application/json;q=0.5, application/yaml;q=0.9")).to_request(),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(content_type(&resp), "application/yaml");
}

#[actix_rt::test]
async fn test_web_ast_yaml_accept_emits_yaml() {
    // Negotiation is shared across endpoints: prove a second endpoint honours
    // it too, guarding against a per-handler regression.
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/v1/ast")
        .insert_header(("content-type", "application/json"))
        .insert_header(("accept", "application/yaml"))
        .set_payload(ast_request_body().to_string())
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(content_type(&resp), "application/yaml");
    let body = test::read_body(resp).await;
    let parsed: Value = serde_saphyr::from_slice(&body).unwrap();
    assert_eq!(parsed["id"], Value::from("ct-515"));
}

#[actix_rt::test]
async fn test_web_ast_unsupported_accept_is_406() {
    let app = test::init_service(
        App::new()
            .app_data(test_config())
            .configure(configure_routes),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/v1/ast")
        .insert_header(("content-type", "application/json"))
        .insert_header(("accept", "text/html"))
        .set_payload(ast_request_body().to_string())
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::NOT_ACCEPTABLE);
    let body = test::read_body(resp).await;
    let parsed: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(parsed["error_kind"], json!("not_acceptable"));
}

// --- CORS (`--cors`, #694) ---------------------------------------------
//
// CORS is opt-in and off by default. These tests build the app via the
// production `configure_routes` so they exercise the real routing, the
// per-resource OPTIONS/Allow fallback (#655), and the `cors_middleware`
// layered on top. `cors_app` mirrors `run_with_timeout`'s wiring: it
// registers the `CorsPolicy` as app data and wraps the `from_fn` middleware
// under a `Condition` keyed on whether the policy is enabled, so the default
// (`Disabled`) build carries no CORS layer at all.

use crate::web::cors::{CorsPolicy, cors_middleware};

/// Header name shorthands for the CORS assertions.
const ACAO: http::header::HeaderName = http::header::ACCESS_CONTROL_ALLOW_ORIGIN;
const ACAM: http::header::HeaderName = http::header::ACCESS_CONTROL_ALLOW_METHODS;
const ACAH: http::header::HeaderName = http::header::ACCESS_CONTROL_ALLOW_HEADERS;
const ACAC: http::header::HeaderName = http::header::ACCESS_CONTROL_ALLOW_CREDENTIALS;

/// Builds an app wired exactly like `run_with_timeout` for the given policy.
///
/// The `Condition` + `from_fn` wrapping yields an `EitherBody` response, so
/// the response body type is spelled out explicitly here.
fn cors_app(
    policy: CorsPolicy,
) -> App<
    impl actix_web::dev::ServiceFactory<
        actix_web::dev::ServiceRequest,
        Config = (),
        Response = actix_web::dev::ServiceResponse<
            actix_web::body::EitherBody<actix_web::body::BoxBody>,
        >,
        Error = actix_web::Error,
        InitError = (),
    >,
> {
    let enabled = policy != CorsPolicy::Disabled;
    App::new()
        .wrap(actix_web::middleware::Condition::new(
            enabled,
            actix_web::middleware::from_fn(cors_middleware),
        ))
        .app_data(test_config())
        .app_data(web::Data::new(policy))
        .configure(configure_routes)
}

#[actix_rt::test]
async fn test_cors_disabled_emits_no_headers() {
    let app = test::init_service(cors_app(CorsPolicy::Disabled)).await;
    // A cross-origin GET against an introspection route: with CORS off the
    // response must carry no `Access-Control-Allow-Origin` at all.
    let req = test::TestRequest::get()
        .uri("/v1/ping")
        .insert_header((http::header::ORIGIN, "https://app.example"))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        resp.headers().get(ACAO).is_none(),
        "CORS off must emit no Access-Control-Allow-Origin"
    );
}

#[actix_rt::test]
async fn test_cors_disabled_preflight_has_no_cors_headers() {
    let app = test::init_service(cors_app(CorsPolicy::Disabled)).await;
    // The OPTIONS preflight still works as a method-discovery probe (204 +
    // Allow, #655), but carries no CORS decoration when CORS is off.
    let req = test::TestRequest::default()
        .method(http::Method::OPTIONS)
        .uri("/v1/metrics")
        .insert_header((http::header::ORIGIN, "https://app.example"))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    assert!(resp.headers().get(http::header::ALLOW).is_some());
    assert!(
        resp.headers().get(ACAO).is_none(),
        "preflight must not be CORS-decorated when CORS is off"
    );
}

#[actix_rt::test]
async fn test_cors_allow_list_echoes_listed_origin() {
    let app = test::init_service(cors_app(CorsPolicy::AllowList(vec![
        "https://app.example".to_owned(),
    ])))
    .await;
    let req = test::TestRequest::get()
        .uri("/v1/ping")
        .insert_header((http::header::ORIGIN, "https://app.example"))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    // A listed origin is echoed back verbatim (never `*`), with a
    // `Vary: Origin` so caches do not cross-pollinate origins.
    assert_eq!(resp.headers().get(ACAO).unwrap(), "https://app.example");
    // Exactly one `Vary: Origin` — the middleware appends it once and must not
    // duplicate it on the matched path (#859).
    let vary: Vec<_> = resp.headers().get_all(http::header::VARY).collect();
    assert_eq!(vary.len(), 1, "matched origin must carry one Vary entry");
    assert_eq!(vary[0], "Origin");
    // Credentials are never advertised (the API has no auth/cookies).
    assert!(resp.headers().get(ACAC).is_none());
}

#[actix_rt::test]
async fn test_cors_allow_list_blocks_unlisted_origin() {
    let app = test::init_service(cors_app(CorsPolicy::AllowList(vec![
        "https://app.example".to_owned(),
    ])))
    .await;
    let req = test::TestRequest::get()
        .uri("/v1/ping")
        .insert_header((http::header::ORIGIN, "https://evil.example"))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    // No header for an unlisted origin → the browser blocks the read.
    assert!(
        resp.headers().get(ACAO).is_none(),
        "an unlisted origin must receive no Access-Control-Allow-Origin"
    );
    // …but the response shape still depends on `Origin` under an allow-list
    // (a listed origin would have gotten a header), so a shared cache must
    // key on it here too — otherwise this no-CORS body could be served to a
    // listed origin (#859, RFC 9110 §12.5.5).
    assert_eq!(
        resp.headers().get(http::header::VARY).unwrap(),
        "Origin",
        "an unmatched allow-list response must still carry Vary: Origin"
    );
}

#[actix_rt::test]
async fn test_cors_wildcard_echoes_star() {
    let app = test::init_service(cors_app(CorsPolicy::Wildcard)).await;
    let req = test::TestRequest::get()
        .uri("/v1/ping")
        .insert_header((http::header::ORIGIN, "https://anything.example"))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    // The explicit wide-open opt-in answers every origin with a literal `*`,
    // and still never sets credentials (a `*` + credentials is invalid).
    assert_eq!(resp.headers().get(ACAO).unwrap(), "*");
    assert!(resp.headers().get(http::header::VARY).is_none());
    assert!(resp.headers().get(ACAC).is_none());
}

#[actix_rt::test]
async fn test_cors_preflight_advertises_methods_and_echoes_headers() {
    let app = test::init_service(cors_app(CorsPolicy::AllowList(vec![
        "https://app.example".to_owned(),
    ])))
    .await;
    // A real browser preflight: OPTIONS + Origin + the requested method and
    // headers. The middleware layers CORS on top of the #655 OPTIONS->204
    // handler, sourcing `Access-Control-Allow-Methods` from the resource's
    // own `Allow` header so it matches the real routing table.
    let req = test::TestRequest::default()
        .method(http::Method::OPTIONS)
        .uri("/v1/metrics")
        .insert_header((http::header::ORIGIN, "https://app.example"))
        .insert_header((http::header::ACCESS_CONTROL_REQUEST_METHOD, "POST"))
        .insert_header((
            http::header::ACCESS_CONTROL_REQUEST_HEADERS,
            "content-type, x-custom",
        ))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    assert_eq!(resp.headers().get(ACAO).unwrap(), "https://app.example");
    // `/metrics` is POST-only; the Allow header (POST, OPTIONS) is mirrored
    // into Access-Control-Allow-Methods verbatim.
    assert_eq!(resp.headers().get(ACAM).unwrap(), "POST, OPTIONS");
    // The requested headers are echoed back verbatim.
    assert_eq!(resp.headers().get(ACAH).unwrap(), "content-type, x-custom");
    assert!(resp.headers().get(ACAC).is_none());
}

#[actix_rt::test]
async fn test_cors_preflight_falls_back_to_default_headers() {
    let app = test::init_service(cors_app(CorsPolicy::Wildcard)).await;
    // A bare preflight with no Access-Control-Request-Headers gets the
    // documented static fallback set.
    let req = test::TestRequest::default()
        .method(http::Method::OPTIONS)
        .uri("/v1/metrics")
        .insert_header((http::header::ORIGIN, "https://app.example"))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    assert_eq!(resp.headers().get(ACAH).unwrap(), "Content-Type, Accept");
}

#[actix_rt::test]
async fn test_cors_allow_list_same_origin_request_gets_no_headers() {
    let app = test::init_service(cors_app(CorsPolicy::AllowList(vec![
        "https://app.example".to_owned(),
    ])))
    .await;
    // No Origin header → a same-origin request: the allow-list emits nothing
    // (and the `?` short-circuit must not panic).
    let req = test::TestRequest::get().uri("/v1/ping").to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(resp.headers().get(ACAO).is_none());
    // A same-origin (no `Origin`) response under an allow-list still depends
    // on `Origin` — a cross-origin listed request would have been decorated —
    // so it must carry `Vary: Origin` to keep a shared cache from serving this
    // bare response to a listed origin (#859).
    assert_eq!(
        resp.headers().get(http::header::VARY).unwrap(),
        "Origin",
        "a same-origin allow-list response must still carry Vary: Origin"
    );
}

/// A library parse failure escaping a `run_parse` closure becomes the
/// existing sanitized `500` rather than an `expect(FEATURES_PINNED)`
/// panic (#1152).
///
/// Unreachable end-to-end by construction — the web crate pins
/// `all-languages`, so `LanguageDisabled` cannot be produced by a
/// request, and `MetricsError` is `#[non_exhaustive]` exactly so that a
/// future variant can be. That is why the `expect` was wrong and why
/// this asserts on the mapping directly.
///
/// The correlation id must survive (ops correlate the 500 to the
/// request) while the cause must not (it is logged, never returned) —
/// the same split `assert_error_sanitized` pins for the other variants.
#[traced_test]
#[actix_web::test]
async fn a_library_metrics_error_maps_to_a_sanitized_internal_error() {
    let err = ParseError::from_metrics("id-1152", MetricsError::LanguageDisabled(LANG::Rust));

    assert!(
        matches!(&err, ParseError::Internal { id } if id == "id-1152"),
        "the correlation id must survive the mapping, got {err:?}",
    );

    let response = err.error_response();
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);

    let body = actix_web::body::to_bytes(response.into_body())
        .await
        .unwrap();
    let json: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["id"], json!("id-1152"));
    assert_eq!(json["error_kind"], json!("internal_error"));
    assert_eq!(
        json["error"],
        json!(INTERNAL_SERVER_ERROR),
        "the client body must stay generic and never name the language",
    );

    // The cause is logged server-side instead, so ops can tell this 500
    // apart from a panicked task without it reaching the client.
    assert!(logs_contain("Parse failed"));
    assert!(logs_contain("id-1152"));
}
