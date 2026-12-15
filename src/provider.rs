//! Laravel for Rust integration.
//!
//! Register the provider in `src/app.rs`:
//!
//! ```no_run
//! use laravel::Application;
//! use laravel_kh_payment::KhPaymentServiceProvider;
//!
//! # fn configure() -> laravel::foundation::ApplicationBuilder {
//! Application::configure().with_providers(|providers| {
//!     providers.add(KhPaymentServiceProvider);
//! })
//! # }
//! ```
//!
//! Then inject the manager into any handler:
//!
//! ```no_run
//! use laravel::container::Inject;
//! use laravel_kh_payment::{Currency, KhPaymentManager};
//!
//! async fn status(kh: Inject<KhPaymentManager>) -> laravel::Result<String> {
//!     let result = kh.for_currency(Currency::Huf)?.status("ff41e84b7e33@HA").await?;
//!     Ok(result.status().map(|s| s.to_string()).unwrap_or_default())
//! }
//! ```

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;

use crate::config::KhPaymentConfig;
use crate::manager::KhPaymentManager;

/// Reads `KH_PAYMENT_*` from the application's environment and binds a
/// [`KhPaymentManager`] singleton.
///
/// The configuration is registered as a [`KhPaymentConfig`] section, so an
/// application can adjust it in `with_config` with
/// `config.section_mut::<KhPaymentConfig>()`. A half-configured account stops
/// the application at boot with every missing variable listed.
#[derive(Debug, Clone, Copy, Default)]
pub struct KhPaymentServiceProvider;

impl ServiceProvider for KhPaymentServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.set(KhPaymentConfig::from_lookup(|key| env.get::<String>(key)));
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(async |app: Container| {
            let config = app.config().section::<KhPaymentConfig>();
            Ok(KhPaymentManager::from_config(config)?)
        });
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        app.config().section::<KhPaymentConfig>().validate()?;
        Ok(())
    }
}
