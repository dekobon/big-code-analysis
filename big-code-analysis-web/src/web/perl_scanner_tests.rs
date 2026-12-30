use actix_web::{http::StatusCode, test};
use serde_json::{Value, json};

use super::*;

fn scanner_config() -> web::Data<ParseConfig> {
    web::Data::new(ParseConfig {
        timeout: None,
        semaphore: Arc::new(Semaphore::new(1)),
        orphaned_tasks: Arc::new(AtomicUsize::new(0)),
        max_orphaned_tasks: 64,
        max_body_size: 4 * 1024 * 1024,
    })
}

#[actix_rt::test]
async fn perl_scanner_requests_answer_and_leave_ping_available() {
    let config = scanner_config();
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

#[cfg(target_os = "linux")]
fn resident_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

// Keep other tests' allocations out of the RSS measurement under libtest.
#[cfg(target_os = "linux")]
#[actix_rt::test]
async fn repeated_perl_heredocs_release_scanner_storage() {
    const CHILD: &str = "BCA_PERL_RSS_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "web::server::perl_scanner_tests::repeated_perl_heredocs_release_scanner_storage",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("RSS KiB"),
            "{output:?}"
        );
        return;
    }

    let app = test::init_service(
        App::new()
            .app_data(scanner_config())
            .configure(configure_routes),
    )
    .await;
    let body = json!({"id": "rss", "file_name": "batch.pl", "code": "<<A;\nA\n".repeat(1024)});
    let mut samples = Vec::with_capacity(4);
    for i in 1..=32 {
        let request = test::TestRequest::post()
            .uri("/v1/metrics")
            .set_json(&body)
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), StatusCode::OK);
        let result: Value = test::read_body_json(response).await;
        assert_eq!(result["root"]["metrics"]["loc"]["lloc"], 1024);
        if i % 8 == 0 {
            samples.push(resident_kib());
        }
    }
    // After warmup the former queue leak retained about 24 MiB over 24 requests.
    println!("RSS KiB: {samples:?}");
    assert!(samples[3] < samples[0] + 12 * 1024, "RSS KiB: {samples:?}");
}
