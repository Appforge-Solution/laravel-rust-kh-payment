//! The client against an in-process fake gateway with ephemeral keys.

mod common;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chrono::{TimeZone, Utc};
use common::{
    MockResponse, MockServer, gateway_answer, keys, merchant_signed, private_pem, public_pem, signed_answer, unescape,
};
use laravel_kh_payment::{
    Client, Currency, Customer, Error, KhPaymentManager, MerchantConfig, PayMethod, PaymentRequest, PaymentStatus,
    Secret, format_dttm,
};
use serde_json::{Value, json};

const DTTM: &str = "20261215130000";

fn client(server: &MockServer, currency: Option<Currency>) -> Client {
    let mut config = MerchantConfig::new("M1TEST1234", private_pem(&keys().merchant))
        .gateway_public_key(public_pem(&keys().gateway))
        .base_url(server.url());
    config.currency = currency;
    Client::new(config)
        .unwrap()
        .with_clock(|| Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap())
}

fn request() -> PaymentRequest {
    PaymentRequest::new(
        "1042",
        Currency::Huf,
        1_999_000,
        "https://shop.example.org/payments/kh/return",
    )
    .item_with_description("Order 1042", 1, 1_999_000, "Webshop order")
    .merchant_data("order:1042")
}

fn answer(extra: &[(&str, Value)]) -> MockResponse {
    let mut fields = vec![
        ("payId", json!("ff41e84b7e33@HA")),
        ("dttm", json!("20261215130001")),
        ("resultCode", json!(0)),
        ("resultMessage", json!("OK")),
    ];
    fields.extend(extra.iter().cloned());
    gateway_answer(&fields)
}

fn signature_from(path: &str, prefix: &str) -> String {
    let rest = path
        .strip_prefix(prefix)
        .unwrap_or_else(|| panic!("{path} does not start with {prefix}"));
    assert!(
        !rest.contains(['+', '/', '=']),
        "signature segment not fully escaped: {rest}"
    );
    unescape(rest)
}

#[tokio::test]
async fn init_signs_the_request_and_verifies_the_answer() {
    let server = MockServer::start().await;
    server.on("POST", "/payment/init", answer(&[("paymentStatus", json!(1))]));

    let result = client(&server, Some(Currency::Huf))
        .init(&request().ttl_sec(900))
        .await
        .unwrap();

    assert_eq!(result.pay_id, "ff41e84b7e33@HA");
    assert!(result.is_ok() && !result.is_paid());
    assert_eq!(result.status(), Some(PaymentStatus::Initiated));
    let sent = &server.requests()[0];
    let merchant_data = STANDARD.encode("order:1042");
    let expected = format!(
        "M1TEST1234|1042|{DTTM}|payment|card|1999000|HUF|true|https://shop.example.org/payments/kh/return|POST|Order 1042|1|1999000|Webshop order|{merchant_data}|hu|900"
    );
    assert!(
        merchant_signed(&expected, sent.json()["signature"].as_str().unwrap()),
        "request signature"
    );
    assert!(sent.text().starts_with(&format!(
        r#"{{"merchantId":"M1TEST1234","orderNo":"1042","dttm":"{DTTM}","payOperation":"payment","payMethod":"card","totalAmount":1999000,"currency":"HUF","closePayment":true,"#
    )));
    assert_eq!(sent.header("content-type"), Some("application/json"));
}

#[tokio::test]
async fn declined_init_and_custom_payment() {
    let server = MockServer::start().await;
    server.on(
        "POST",
        "/payment/init",
        gateway_answer(&[
            ("payId", json!("7624c5e60252@HA")),
            ("dttm", json!("20220125131601")),
            ("resultCode", json!(110)),
            ("resultMessage", json!("Currency parameter USD not allowed")),
            ("paymentStatus", json!(6)),
        ]),
    );
    server.on(
        "POST",
        "/payment/init",
        answer(&[("paymentStatus", json!(1)), ("customerCode", json!("E61EC8"))]),
    );
    let kh = client(&server, Some(Currency::Huf));

    let declined = kh.init(&request()).await.unwrap();
    assert!(!declined.is_ok());
    assert_eq!(declined.status(), Some(PaymentStatus::Denied));

    let custom = PaymentRequest::new(
        "1042",
        Currency::Huf,
        1_999_000,
        "https://shop.example.org/payments/kh/return",
    )
    .item_with_description("Order 1042", 1, 1_999_000, "Webshop order")
    .authorize_only()
    .pay_method(PayMethod::CardLowValue)
    .custom_payment(Some(Utc.with_ymd_and_hms(2027, 1, 10, 10, 0, 0).unwrap()));
    let result = kh.init(&custom).await.unwrap();
    assert_eq!(result.customer_code.as_deref(), Some("E61EC8"));
    let body = server.requests()[1].json();
    assert_eq!(body["customExpiry"], "20270110110000");
    let expected = format!(
        "M1TEST1234|1042|{DTTM}|customPayment|card#LVP|1999000|HUF|false|https://shop.example.org/payments/kh/return|POST|Order 1042|1|1999000|Webshop order|hu|20270110110000"
    );
    assert!(merchant_signed(&expected, body["signature"].as_str().unwrap()));
}

#[tokio::test]
async fn process_url_and_status_are_signed_in_the_path() {
    let server = MockServer::start().await;
    let kh = client(&server, Some(Currency::Huf));

    let url = kh.process_url("ff41e84b7e33@HA").unwrap();
    let path = url.strip_prefix(server.url()).unwrap();
    let signature = signature_from(path, &format!("/payment/process/M1TEST1234/ff41e84b7e33%40HA/{DTTM}/"));
    assert!(merchant_signed(
        &format!("M1TEST1234|ff41e84b7e33@HA|{DTTM}"),
        &signature
    ));
    assert!(server.requests().is_empty(), "process is a browser redirect");

    server.on(
        "GET",
        "/payment/status/",
        answer(&[("paymentStatus", json!(4)), ("authCode", json!("F7A23E"))]),
    );
    let status = kh.status("ff41e84b7e33@HA").await.unwrap();
    assert!(status.is_paid() && status.status().unwrap().can_close());
    assert_eq!(status.auth_code.as_deref(), Some("F7A23E"));
    let sent = &server.requests()[0];
    let signature = signature_from(
        &sent.path,
        &format!("/payment/status/M1TEST1234/ff41e84b7e33%40HA/{DTTM}/"),
    );
    assert!(merchant_signed(
        &format!("M1TEST1234|ff41e84b7e33@HA|{DTTM}"),
        &signature
    ));
}

#[tokio::test]
async fn close_reverse_refund_and_echo() {
    let server = MockServer::start().await;
    let kh = client(&server, Some(Currency::Huf));
    let base = format!("M1TEST1234|ff41e84b7e33@HA|{DTTM}");

    server.on(
        "PUT",
        "/payment/close",
        answer(&[("paymentStatus", json!(7)), ("authCode", json!("F7A23E"))]),
    );
    assert_eq!(
        kh.close("ff41e84b7e33@HA", None).await.unwrap().status(),
        Some(PaymentStatus::WaitingForSettlement)
    );
    let body = server.requests()[0].json();
    assert_eq!(body.as_object().unwrap().len(), 4);
    assert!(merchant_signed(&base, body["signature"].as_str().unwrap()));

    kh.close("ff41e84b7e33@HA", Some(1_000_000)).await.unwrap();
    assert!(merchant_signed(
        &format!("{base}|1000000"),
        server.requests()[1].json()["signature"].as_str().unwrap()
    ));

    server.on("PUT", "/payment/reverse", answer(&[("paymentStatus", json!(5))]));
    assert_eq!(
        kh.reverse("ff41e84b7e33@HA").await.unwrap().status(),
        Some(PaymentStatus::Reversed)
    );

    server.on(
        "PUT",
        "/payment/refund",
        answer(&[("paymentStatus", json!(8)), ("authCode", json!("F7A23E"))]),
    );
    kh.refund("ff41e84b7e33@HA", Some(50_000)).await.unwrap();
    let body = server.requests_to("/payment/refund")[0].json();
    assert_eq!(body["amount"], 50_000);
    assert!(merchant_signed(
        &format!("{base}|50000"),
        body["signature"].as_str().unwrap()
    ));

    let echo = gateway_answer(&[
        ("dttm", json!("20261215130001")),
        ("resultCode", json!(0)),
        ("resultMessage", json!("OK")),
    ]);
    server.on("POST", "/echo", echo.clone());
    assert!(kh.echo().await.unwrap().is_ok());
    assert!(merchant_signed(
        &format!("M1TEST1234|{DTTM}"),
        server.requests_to("/echo")[0].json()["signature"].as_str().unwrap()
    ));

    server.on("GET", "/echo/", echo);
    assert!(kh.echo_get().await.unwrap().is_ok());
    let sent = server
        .requests()
        .into_iter()
        .find(|r| r.method == "GET" && r.path.starts_with("/echo/"))
        .unwrap();
    assert!(merchant_signed(
        &format!("M1TEST1234|{DTTM}"),
        &signature_from(&sent.path, &format!("/echo/M1TEST1234/{DTTM}/"))
    ));
}

#[tokio::test]
async fn untrusted_answers_are_rejected() {
    let server = MockServer::start().await;
    let kh = client(&server, Some(Currency::Huf));
    let fields = [
        ("payId", json!("ff41e84b7e33@HA")),
        ("dttm", json!("20261215130001")),
        ("resultCode", json!(0)),
        ("resultMessage", json!("OK")),
        ("paymentStatus", json!(1)),
    ];

    server.on("GET", "/payment/status/", signed_answer(&keys().attacker, &fields));
    assert!(
        matches!(kh.status("ff41e84b7e33@HA").await, Err(Error::InvalidSignature(_))),
        "foreign key"
    );

    let mut tampered = gateway_answer(&fields);
    tampered.body = String::from_utf8(tampered.body)
        .unwrap()
        .replace(r#""paymentStatus":1"#, r#""paymentStatus":4"#)
        .into_bytes();
    let server = MockServer::start().await;
    let kh = client(&server, Some(Currency::Huf));
    server.on("GET", "/payment/status/", tampered);
    assert!(
        matches!(kh.status("ff41e84b7e33@HA").await, Err(Error::InvalidSignature(_))),
        "tampered"
    );

    let server = MockServer::start().await;
    let kh = client(&server, Some(Currency::Huf));
    server.on("GET", "/payment/status/", MockResponse::ok_json(json!({"payId": "ff41e84b7e33@HA", "dttm": "20261215130001", "resultCode": 0, "resultMessage": "OK", "paymentStatus": 4})));
    assert!(
        matches!(kh.status("ff41e84b7e33@HA").await, Err(Error::InvalidSignature(_))),
        "unsigned"
    );

    let server = MockServer::start().await;
    let kh = client(&server, Some(Currency::Huf));
    server.on(
        "GET",
        "/payment/status/",
        gateway_answer(&[
            ("payId", json!("aaaaaaaaaaaa@HA")),
            ("dttm", json!("20261215130001")),
            ("resultCode", json!(0)),
            ("resultMessage", json!("OK")),
        ]),
    );
    assert!(
        matches!(kh.status("ff41e84b7e33@HA").await, Err(Error::InvalidResponse(_))),
        "other payment"
    );

    let server = MockServer::start().await;
    let kh = client(&server, Some(Currency::Huf));
    server.on("GET", "/payment/status/", MockResponse::json(403, &json!({"resultCode": 110, "resultMessage": "Invalid dttm, accepting only current, received 20211229101112"})));
    match kh.status("ff41e84b7e33@HA").await {
        Err(Error::Api {
            http_status: 403,
            result_code: Some(110),
            result_message: Some(message),
        }) => assert!(message.contains("Invalid dttm")),
        other => panic!("expected Api error, got {other:?}"),
    }
    server.on(
        "POST",
        "/echo",
        MockResponse::bytes(503, "text/html", "<html>maintenance</html>"),
    );
    assert!(matches!(
        kh.echo().await,
        Err(Error::Api {
            http_status: 503,
            result_code: None,
            ..
        })
    ));
}

#[tokio::test]
async fn invalid_requests_never_reach_the_gateway() {
    let server = MockServer::start().await;
    let kh = client(&server, Some(Currency::Huf));
    let url = "https://shop.example.org/r";
    let cases: Vec<(&str, PaymentRequest)> = vec![
        (
            "HUF fillér",
            PaymentRequest::new("1", Currency::Huf, 20_150, url).item("A", 1, 20_150),
        ),
        (
            "HUF cart fillér",
            PaymentRequest::new("1", Currency::Huf, 20_100, url)
                .item("A", 1, 20_050)
                .item("B", 1, 50),
        ),
        (
            "zero total",
            PaymentRequest::new("1", Currency::Huf, 0, url).item("A", 1, 0),
        ),
        (
            "cart sum",
            PaymentRequest::new("1", Currency::Huf, 2_000_000, url).item("A", 1, 1_999_000),
        ),
        ("empty cart", PaymentRequest::new("1", Currency::Huf, 1_000, url)),
        (
            "three items",
            PaymentRequest::new("1", Currency::Huf, 1_000, url)
                .item("A", 1, 1_000)
                .item("B", 1, 0)
                .item("C", 1, 0),
        ),
        (
            "long name",
            PaymentRequest::new("1", Currency::Huf, 1_000, url).item("é".repeat(21), 1, 1_000),
        ),
        (
            "long description",
            PaymentRequest::new("1", Currency::Huf, 1_000, url).item_with_description("A", 1, 1_000, "x".repeat(41)),
        ),
        (
            "pipe name",
            PaymentRequest::new("1", Currency::Huf, 1_000, url).item("A|B", 1, 1_000),
        ),
        (
            "pipe description",
            PaymentRequest::new("1", Currency::Huf, 1_000, url).item_with_description("A", 1, 1_000, "x|y"),
        ),
        (
            "pipe customer",
            request().customer(Customer {
                name: Some("A|B".into()),
                ..Customer::default()
            }),
        ),
        (
            "quantity",
            PaymentRequest::new("1", Currency::Huf, 1_000, url).item("A", 0, 1_000),
        ),
        (
            "order number",
            PaymentRequest::new("12345678901", Currency::Huf, 1_000, url).item("A", 1, 1_000),
        ),
        (
            "non numeric",
            PaymentRequest::new("A-1", Currency::Huf, 1_000, url).item("A", 1, 1_000),
        ),
        ("ttl low", request().ttl_sec(299)),
        ("ttl high", request().ttl_sec(1801)),
        (
            "return url",
            PaymentRequest::new("1", Currency::Huf, 1_000, "ftp://example.org").item("A", 1, 1_000),
        ),
        ("language", request().language("xx")),
        ("merchant data", request().merchant_data("x".repeat(200))),
        (
            "other currency",
            PaymentRequest::new("1", Currency::Eur, 1_050, url).item("A", 1, 1_050),
        ),
        (
            "expiry past",
            request().custom_payment(Some(Utc.with_ymd_and_hms(2026, 12, 15, 11, 59, 0).unwrap())),
        ),
        (
            "expiry > 60d",
            request().custom_payment(Some(Utc.with_ymd_and_hms(2027, 2, 15, 12, 0, 0).unwrap())),
        ),
        (
            "bad metadata email",
            request().customer(Customer {
                email: Some("not-an-email".into()),
                ..Customer::default()
            }),
        ),
        (
            "incomplete address",
            request().order(laravel_kh_payment::Order {
                billing: Some(laravel_kh_payment::Address {
                    address1: Some("Main 1".into()),
                    ..laravel_kh_payment::Address::default()
                }),
                ..laravel_kh_payment::Order::default()
            }),
        ),
    ];
    for (name, request) in cases {
        assert!(matches!(kh.init(&request).await, Err(Error::Validation(_))), "{name}");
    }
    let error = kh.close("ff41e84b7e33@HA", Some(10_050)).await.unwrap_err().to_string();
    assert!(error.contains("201 Ft = 20100"), "{error}");
    assert!(matches!(
        kh.refund("ff41e84b7e33@HA", Some(0)).await,
        Err(Error::Validation(_))
    ));
    assert!(matches!(kh.status("bad|id").await, Err(Error::Validation(_))));
    assert!("CZK".parse::<Currency>().is_err());
    assert!(server.requests().is_empty(), "nothing may reach the gateway");
}

fn callback(fields: &[(&str, &str)]) -> Vec<(String, String)> {
    let text: Vec<&str> = fields.iter().map(|(_, v)| *v).collect();
    let mut params: Vec<(String, String)> = fields.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
    params.push(("signature".into(), common::sign(&keys().gateway, &text.join("|"))));
    params
}

#[tokio::test]
async fn return_callbacks_are_verified() {
    let server = MockServer::start().await;
    let kh = client(&server, Some(Currency::Huf));
    let merchant_data = STANDARD.encode("order:1042");
    let params = callback(&[
        ("payId", "ff41e84b7e33@HA"),
        ("dttm", "20220125131610"),
        ("resultCode", "0"),
        ("resultMessage", "OK"),
        ("paymentStatus", "7"),
        ("authCode", "F7A23E"),
        ("merchantData", &merchant_data),
    ]);

    let result = kh.verify_return(params.clone()).unwrap();
    assert!(result.is_paid());
    assert_eq!(result.merchant_data.as_deref(), Some("order:1042"));
    assert_eq!(result.status(), Some(PaymentStatus::WaitingForSettlement));

    let spaced: Vec<(String, String)> = params
        .iter()
        .map(|(k, v)| {
            (
                k.clone(),
                if k == "signature" {
                    v.replace('+', " ")
                } else {
                    v.clone()
                },
            )
        })
        .collect();
    assert!(kh.verify_return(spaced).is_ok(), "space-decoded signature");

    let cancelled = callback(&[
        ("payId", "ff41e84b7e33@HA"),
        ("dttm", "20220125131610"),
        ("resultCode", "0"),
        ("resultMessage", "OK"),
        ("paymentStatus", "3"),
    ]);
    let result = kh.verify_return(cancelled).unwrap();
    assert!(result.status().unwrap().is_failed() && !result.is_paid() && result.merchant_data.is_none());

    let mut injected = params.clone();
    injected.push(("statusDetail".into(), "INJECTED".into()));
    assert!(matches!(kh.verify_return(injected), Err(Error::InvalidSignature(_))));
    let tampered: Vec<(String, String)> = params
        .iter()
        .map(|(k, v)| (k.clone(), if k == "paymentStatus" { "4".into() } else { v.clone() }))
        .collect();
    assert!(matches!(kh.verify_return(tampered), Err(Error::InvalidSignature(_))));
    let unsigned: Vec<(String, String)> = params.iter().filter(|(k, _)| k != "signature").cloned().collect();
    assert!(matches!(kh.verify_return(unsigned), Err(Error::InvalidSignature(_))));
    let mut duplicated = params.clone();
    duplicated.push(("payId".into(), "other@HA".into()));
    assert!(matches!(kh.verify_return(duplicated), Err(Error::InvalidResponse(_))));
    let missing = callback(&[
        ("payId", "ff41e84b7e33@HA"),
        ("resultCode", "0"),
        ("resultMessage", "OK"),
    ]);
    assert!(matches!(kh.verify_return(missing), Err(Error::InvalidResponse(_))));
    let pipe_in_value = callback(&[
        ("payId", "ff41e84b7e33@HA"),
        ("dttm", "20220125131610"),
        ("resultCode", "0"),
        ("resultMessage", "OK|INJECTED"),
    ]);
    assert!(matches!(
        kh.verify_return(pipe_in_value),
        Err(Error::InvalidResponse(_))
    ));
    assert!(PaymentStatus::RefundProcessing.is_pending());
    assert!(!PaymentStatus::RefundProcessing.is_refunded());
    assert!(PaymentStatus::Returned.is_refunded());
    assert!(PaymentStatus::Returned.can_refund());
    assert!(!PaymentStatus::WaitingForSettlement.can_refund());
}

#[tokio::test]
async fn manager_scopes_accounts_by_currency() {
    let server = MockServer::start().await;
    let account = |name: &str, id: &str, currency: Currency| {
        MerchantConfig::new(id, common::pkcs8_pem(&keys().merchant))
            .name(name)
            .currency(currency)
            .gateway_public_key(public_pem(&keys().gateway))
            .base_url(server.url())
    };
    let manager = KhPaymentManager::new(
        vec![
            account("huf", "M1HUF00001", Currency::Huf),
            account("eur", "M1EUR00001", Currency::Eur),
        ],
        None,
    )
    .unwrap();
    assert_eq!(manager.accounts(), ["huf", "eur"]);
    assert_eq!(manager.default_account().unwrap().merchant_id(), "M1HUF00001");
    assert_eq!(manager.for_currency(Currency::Eur).unwrap().merchant_id(), "M1EUR00001");
    assert!(matches!(manager.for_currency(Currency::Usd), Err(Error::Config(_))));
    assert!(matches!(manager.account("usd"), Err(Error::Config(_))));

    server.on("POST", "/payment/init", answer(&[("paymentStatus", json!(1))]));
    manager
        .init(
            &PaymentRequest::new("1042", Currency::Eur, 1_050, "https://shop.example.org/r").item(
                "Order 1042",
                1,
                1_050,
            ),
        )
        .await
        .unwrap();
    assert_eq!(server.requests()[0].json()["merchantId"], "M1EUR00001");

    let params = callback(&[
        ("payId", "ff41e84b7e33@HA"),
        ("dttm", "20220125131610"),
        ("resultCode", "0"),
        ("resultMessage", "OK"),
        ("paymentStatus", "4"),
    ]);
    assert_eq!(
        manager.verify_return(params).unwrap().status(),
        Some(PaymentStatus::Confirmed)
    );
    assert!(
        KhPaymentManager::new(
            vec![
                account("huf", "M1HUF00001", Currency::Huf),
                account("huf", "M1HUF00002", Currency::Huf)
            ],
            None
        )
        .is_err()
    );
}

#[test]
fn bundled_keys_defaults_and_redaction() {
    use rsa::pkcs8::EncodePublicKey;
    use rsa::sha2::{Digest, Sha256};
    for (pem, fingerprint) in [
        (
            laravel_kh_payment::SANDBOX_PUBLIC_KEY,
            "222c8c9b4dfc3fcdeb6038d2e26a0c5bd12e5723a4b8b92041d7400ac527f411",
        ),
        (
            laravel_kh_payment::PRODUCTION_PUBLIC_KEY,
            "016d9e8ea22646daa0dd53e5760caba225e80c9bdad818293a0119abef727c29",
        ),
    ] {
        let key = laravel_kh_payment::parse_public_key(pem).unwrap();
        let der = key.to_public_key_der().unwrap();
        let digest = Sha256::digest(der.as_bytes());
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, fingerprint);
    }
    assert_eq!(laravel_kh_payment::SANDBOX_URL, "https://api.sandbox.khpos.hu/api/v1.0");
    assert_eq!(laravel_kh_payment::PRODUCTION_URL, "https://api.khpos.hu/api/v1.0");
    assert_eq!(
        format_dttm(Utc.with_ymd_and_hms(2026, 7, 1, 12, 0, 0).unwrap()),
        "20260701140000"
    );

    let pem = private_pem(&keys().merchant);
    let secret_line = pem.lines().nth(3).unwrap().to_owned();
    let config = MerchantConfig::new("M1TEST1234", pem.replace('\n', "\\n"));
    let kh = Client::new(config.clone()).unwrap();
    assert_eq!(kh.base_url(), laravel_kh_payment::SANDBOX_URL, "sandbox is the default");
    for dump in [
        format!("{config:?}"),
        format!("{kh:?}"),
        format!("{:?}", Secret::new(pem.clone())),
    ] {
        assert!(!dump.contains(&secret_line) && dump.contains("[redacted]"), "{dump}");
    }
    let error = Client::new(MerchantConfig::new("M1TEST1234", "not-a-key-and-not-a-file"))
        .unwrap_err()
        .to_string();
    assert!(!error.contains("not-a-key"), "{error}");
    assert!(Client::new(MerchantConfig::new("M1TEST1234", pem.clone()).base_url("http://api.example.org")).is_err());
    assert!(Client::new(MerchantConfig::new("M1|TEST", pem)).is_err());
}
