use actix_web::{http::StatusCode, test};
use serde_json::{Value, json};

use super::*;

#[actix_rt::test]
async fn perl_scanner_requests_answer_and_leave_ping_available() {
    let config = web::Data::new(ParseConfig {
        timeout: None,
        semaphore: Arc::new(Semaphore::new(1)),
        orphaned_tasks: Arc::new(AtomicUsize::new(0)),
        max_orphaned_tasks: 64,
        max_body_size: 4 * 1024 * 1024,
    });
    let permits = Arc::clone(&config.semaphore);
    let app = test::init_service(App::new().app_data(config).configure(configure_routes)).await;
    let word = "A".repeat(1100);
    let cases = [
        format!("<<{word};\n{word}\n"),
        format!("<<END;\n{word}\nEND\n"),
        format!("qq{{{}", "{".repeat(100_000)),
        "$\u{390c3}".to_owned(),
        "<<A;\nA\n<<~B;\n B\n# comment\n1;\n".to_owned(),
    ];
    for code in cases {
        let request = test::TestRequest::post()
            .uri("/v1/ast")
            .set_json(json!({ "id": "perl-scanner", "file_name": "test.pl", "code": code, "comment": false, "span": false }))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value = test::read_body_json(response).await;
        assert_eq!(body["id"], "perl-scanner");
        assert_eq!(body["root"]["type"], "source_file", "{body}");
        assert_eq!(permits.available_permits(), 1);

        let request = test::TestRequest::get().uri("/v1/ping").to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(test::read_body(response).await.is_empty());
    }

    let request = test::TestRequest::post()
        .uri("/v1/metrics")
        .set_json(json!({
            "id": "perl-heredoc",
            "file_name": "test.pl",
            "code": "<<A;\nA\n<<~B;\n B\n# comment\n1;\n"
        }))
        .to_request();
    let response = test::call_service(&app, request).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = test::read_body_json(response).await;
    assert_eq!(body["id"], "perl-heredoc");
    assert_eq!(body["root"]["metrics"]["loc"]["cloc"], 1);
    assert_eq!(body["root"]["metrics"]["loc"]["lloc"], 3);
    assert_eq!(permits.available_permits(), 1);

    let request = test::TestRequest::get().uri("/v1/ping").to_request();
    let response = test::call_service(&app, request).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(test::read_body(response).await.is_empty());
}
