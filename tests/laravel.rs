//! The Laravel for Rust service provider, exercised through a real test application.

#![cfg(feature = "laravel")]

mod common;

use common::{MockServer, gateway_answer, keys, merchant_signed, private_pem, public_pem};
use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use laravel_kh_payment::{Currency, Environment, KhPaymentConfig, KhPaymentManager, KhPaymentServiceProvider};
use serde_json::json;

fn configure() -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(KhPaymentServiceProvider);
        })
}

fn one_line(pem: &str) -> String {
    pem.replace('\n', "\\n")
}

#[laravel::test]
async fn binds_the_manager_from_the_application_environment() {
    let server = MockServer::start().await;
    server.on(
        "POST",
        "/echo",
        gateway_answer(&[
            ("dttm", json!("20261215130001")),
            ("resultCode", json!(0)),
            ("resultMessage", json!("OK")),
        ]),
    );
    let key = one_line(&private_pem(&keys().merchant));
    let gateway = one_line(&public_pem(&keys().gateway));
    let app = configure()
        .with_envs([
            ("KH_PAYMENT_EUR_MERCHANT_ID", "M1EUR00001"),
            ("KH_PAYMENT_EUR_PRIVATE_KEY", key.as_str()),
            ("KH_PAYMENT_ACCOUNTS", "webshop2"),
            ("KH_PAYMENT_WEBSHOP2_MERCHANT_ID", "M1WEB00002"),
            ("KH_PAYMENT_WEBSHOP2_PRIVATE_KEY", key.as_str()),
            ("KH_PAYMENT_WEBSHOP2_CURRENCY", "usd"),
            ("KH_PAYMENT_GATEWAY_PUBLIC_KEY", gateway.as_str()),
            ("KH_PAYMENT_BASE_URL", server.url()),
        ])
        .create();

    let kh = app.resolve::<KhPaymentManager>().await;
    assert_eq!(kh.accounts(), ["eur", "webshop2"]);
    let usd = kh.for_currency(Currency::Usd).unwrap();
    assert_eq!(usd.merchant_id(), "M1WEB00002");
    assert_eq!(usd.environment(), Environment::Sandbox);
    assert!(kh.default_account().unwrap().echo().await.unwrap().is_ok());
    let sent = &server.requests()[0];
    let body = sent.json();
    assert_eq!(body["merchantId"], "M1EUR00001");
    assert!(merchant_signed(
        &format!("M1EUR00001|{}", body["dttm"].as_str().unwrap()),
        body["signature"].as_str().unwrap()
    ));

    let again = app.resolve::<KhPaymentManager>().await;
    assert!(std::ptr::eq(&*kh, &*again), "the manager is a singleton");
}

#[laravel::test]
async fn applications_can_adjust_the_config_section() {
    let key = one_line(&private_pem(&keys().merchant));
    let app = configure()
        .with_envs([
            ("KH_PAYMENT_HUF_MERCHANT_ID", "M1HUF00001"),
            ("KH_PAYMENT_HUF_PRIVATE_KEY", key.as_str()),
        ])
        .with_config(|config, _| {
            config.section_mut::<KhPaymentConfig>().sandbox = false;
        })
        .create();

    let kh = app.resolve::<KhPaymentManager>().await;
    assert_eq!(
        kh.default_account().unwrap().base_url(),
        laravel_kh_payment::PRODUCTION_URL
    );
}

#[laravel::test]
async fn a_half_configured_account_stops_the_application_at_boot() {
    let error = configure()
        .with_envs([("KH_PAYMENT_USD_MERCHANT_ID", "M1USD00001")])
        .create()
        .boot()
        .await
        .expect_err("booting should fail")
        .to_string();
    assert!(error.contains("KH_PAYMENT_USD_PRIVATE_KEY"), "{error}");
}

#[laravel::test]
async fn an_unconfigured_application_still_boots() {
    let app = configure().create();
    app.boot().await.unwrap();
    assert!(app.resolve::<KhPaymentManager>().await.accounts().is_empty());
}

#[test]
fn production_needs_an_explicit_false() {
    let lookup = |pairs: &'static [(&'static str, &'static str)]| {
        move |key: &str| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| (*v).to_owned())
    };
    assert!(KhPaymentConfig::from_lookup(lookup(&[])).sandbox);
    assert!(KhPaymentConfig::from_lookup(lookup(&[("KH_PAYMENT_SANDBOX", "yes")])).sandbox);
    assert!(!KhPaymentConfig::from_lookup(lookup(&[("KH_PAYMENT_SANDBOX", "false")])).sandbox);
    assert!(
        KhPaymentConfig::from_lookup(lookup(&[("KH_PAYMENT_ACCOUNTS", "huf")]))
            .validate()
            .is_err()
    );
}
