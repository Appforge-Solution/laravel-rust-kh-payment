//! Environment-driven configuration shared by [`KhPaymentManager::from_env`](crate::KhPaymentManager::from_env)
//! and the Laravel for Rust provider.
//!
//! ```text
//! KH_PAYMENT_SANDBOX=true                  # only false/0/no/off selects production
//! KH_PAYMENT_ACCOUNT=huf                   # default account; empty = first configured
//! KH_PAYMENT_GATEWAY_PUBLIC_KEY=           # override of the bundled K&H key
//! KH_PAYMENT_BASE_URL=                     # API base URL override
//! KH_PAYMENT_HUF_MERCHANT_ID=M1...         # also EUR and USD
//! KH_PAYMENT_HUF_PRIVATE_KEY=/run/secrets/kh_huf.key
//! KH_PAYMENT_ACCOUNTS=webshop2             # extra accounts with
//! KH_PAYMENT_WEBSHOP2_MERCHANT_ID / _PRIVATE_KEY / _CURRENCY
//! ```
//!
//! Blank accounts are skipped. A half-configured account is reported by
//! [`KhPaymentConfig::validate`] with every missing variable listed.

use crate::client::MerchantConfig;
use crate::environment::Environment;
use crate::error::{Result, config};
use crate::request::Currency;
use crate::secret::Secret;

/// One configured merchant account.
#[derive(Debug, Clone)]
pub struct AccountConfig {
    /// Account name (`huf`, `eur`, `usd` or a `KH_PAYMENT_ACCOUNTS` entry).
    pub name: String,
    /// vPOS terminal / gateway ID.
    pub merchant_id: String,
    /// PEM text, `\n`-escaped PEM or a file path.
    pub private_key: Secret,
    /// The account currency.
    pub currency: Option<Currency>,
}

/// The `kh-payment` configuration section.
#[derive(Debug, Clone)]
pub struct KhPaymentConfig {
    /// Sandbox (default) or production.
    pub sandbox: bool,
    /// Default account name.
    pub default_account: Option<String>,
    /// Override of the bundled gateway public key.
    pub gateway_public_key: Option<String>,
    /// API base URL override.
    pub base_url: Option<String>,
    /// Configured accounts, in order.
    pub accounts: Vec<AccountConfig>,
    problems: Vec<String>,
}

impl Default for KhPaymentConfig {
    fn default() -> Self {
        Self {
            sandbox: true,
            default_account: None,
            gateway_public_key: None,
            base_url: None,
            accounts: Vec::new(),
            problems: Vec::new(),
        }
    }
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

impl KhPaymentConfig {
    /// Reads the process environment.
    #[must_use]
    pub fn from_env() -> Self {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    /// Reads variables through `lookup` (the Laravel provider passes the application's `Env`).
    #[must_use]
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Self {
        let get = |key: &str| non_empty(lookup(key));
        let mut cfg = Self {
            sandbox: !get("KH_PAYMENT_SANDBOX")
                .is_some_and(|v| matches!(v.to_ascii_lowercase().as_str(), "false" | "0" | "no" | "off")),
            default_account: get("KH_PAYMENT_ACCOUNT").map(|v| v.to_ascii_lowercase()),
            gateway_public_key: get("KH_PAYMENT_GATEWAY_PUBLIC_KEY"),
            base_url: get("KH_PAYMENT_BASE_URL"),
            ..Self::default()
        };
        let mut names: Vec<String> = vec!["huf".into(), "eur".into(), "usd".into()];
        for name in get("KH_PAYMENT_ACCOUNTS")
            .unwrap_or_default()
            .split(',')
            .map(|n| n.trim().to_ascii_lowercase())
            .filter(|n| !n.is_empty())
        {
            let valid = name.starts_with(|c: char| c.is_ascii_lowercase())
                && name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
            if !valid || names.contains(&name) {
                cfg.problems
                    .push("KH_PAYMENT_ACCOUNTS: invalid or duplicate account name".into());
                continue;
            }
            names.push(name);
        }
        for name in names {
            let prefix = format!("KH_PAYMENT_{}_", name.to_ascii_uppercase());
            let merchant_id = get(&format!("{prefix}MERCHANT_ID"));
            let private_key = get(&format!("{prefix}PRIVATE_KEY"));
            let (merchant_id, private_key) = match (merchant_id, private_key) {
                (None, None) => continue,
                (Some(id), Some(key)) => (id, key),
                (id, _) => {
                    let missing = if id.is_none() { "MERCHANT_ID" } else { "PRIVATE_KEY" };
                    cfg.problems.push(format!("{prefix}{missing} is missing"));
                    continue;
                }
            };
            let currency = match name.as_str() {
                "huf" => Some(Currency::Huf),
                "eur" => Some(Currency::Eur),
                "usd" => Some(Currency::Usd),
                _ => match get(&format!("{prefix}CURRENCY")).map(|c| c.parse::<Currency>()) {
                    None => None,
                    Some(Ok(c)) => Some(c),
                    Some(Err(_)) => {
                        cfg.problems.push(format!("{prefix}CURRENCY must be HUF, EUR or USD"));
                        continue;
                    }
                },
            };
            cfg.accounts.push(AccountConfig {
                name,
                merchant_id,
                private_key: Secret::new(private_key),
                currency,
            });
        }
        cfg
    }

    /// Fails when an account is half-configured or an account name is invalid.
    ///
    /// # Errors
    ///
    /// [`Error::Config`](crate::Error::Config) listing every problem.
    pub fn validate(&self) -> Result<()> {
        if self.problems.is_empty() {
            Ok(())
        } else {
            Err(config(self.problems.join("; ")))
        }
    }

    /// The merchant configurations of all accounts.
    #[must_use]
    pub fn merchant_configs(&self) -> Vec<MerchantConfig> {
        self.accounts
            .iter()
            .map(|account| MerchantConfig {
                name: account.name.clone(),
                merchant_id: account.merchant_id.clone(),
                private_key: account.private_key.clone(),
                currency: account.currency,
                environment: Environment::from_sandbox(self.sandbox),
                gateway_public_key: self.gateway_public_key.clone(),
                base_url: self.base_url.clone(),
                timeout: std::time::Duration::from_secs(30),
            })
            .collect()
    }
}
