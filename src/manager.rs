//! Several merchant accounts behind one entry point.

use std::collections::HashMap;

use crate::client::{Client, MerchantConfig, verify_return};
use crate::config::KhPaymentConfig;
use crate::error::{Result, config};
use crate::request::{Currency, PaymentRequest};
use crate::result::PaymentResult;

/// Merchant accounts, typically one vPOS terminal per currency. Cheap to share.
#[derive(Debug, Clone, Default)]
pub struct KhPaymentManager {
    order: Vec<String>,
    clients: HashMap<String, Client>,
    default_account: Option<String>,
}

impl KhPaymentManager {
    /// Builds a client per account. Any invalid account fails the manager.
    ///
    /// # Errors
    ///
    /// [`Error::Config`](crate::Error::Config) for an invalid or duplicate account.
    pub fn new(accounts: Vec<MerchantConfig>, default_account: Option<String>) -> Result<Self> {
        let clients = accounts.into_iter().map(Client::new).collect::<Result<Vec<_>>>()?;
        Self::from_clients(clients, default_account)
    }

    /// Wraps ready clients (for example with a custom HTTP client or clock).
    ///
    /// # Errors
    ///
    /// [`Error::Config`](crate::Error::Config) for duplicate account names.
    pub fn from_clients(clients: Vec<Client>, default_account: Option<String>) -> Result<Self> {
        let mut manager = Self {
            default_account,
            ..Self::default()
        };
        for client in clients {
            let name = client.name().to_owned();
            if manager.clients.insert(name.clone(), client).is_some() {
                return Err(config(format!("duplicate account name [{name}]")));
            }
            manager.order.push(name);
        }
        Ok(manager)
    }

    /// Builds the manager from a validated [`KhPaymentConfig`].
    ///
    /// # Errors
    ///
    /// [`Error::Config`](crate::Error::Config) when the configuration is invalid.
    pub fn from_config(cfg: &KhPaymentConfig) -> Result<Self> {
        cfg.validate()?;
        Self::new(cfg.merchant_configs(), cfg.default_account.clone())
    }

    /// Reads `KH_PAYMENT_*` from the process environment.
    ///
    /// # Errors
    ///
    /// [`Error::Config`](crate::Error::Config) when the configuration is invalid.
    pub fn from_env() -> Result<Self> {
        Self::from_config(&KhPaymentConfig::from_env())
    }

    /// Account names in configuration order.
    #[must_use]
    pub fn accounts(&self) -> Vec<&str> {
        self.order.iter().map(String::as_str).collect()
    }

    /// The named account.
    ///
    /// # Errors
    ///
    /// [`Error::Config`](crate::Error::Config) when it is not configured.
    pub fn account(&self, name: &str) -> Result<&Client> {
        self.clients
            .get(name)
            .ok_or_else(|| config(format!("K&H merchant account [{name}] is not configured")))
    }

    /// The default account (the configured default, else the first account).
    ///
    /// # Errors
    ///
    /// [`Error::Config`](crate::Error::Config) when no account is configured.
    pub fn default_account(&self) -> Result<&Client> {
        match self
            .default_account
            .as_deref()
            .or(self.order.first().map(String::as_str))
        {
            Some(name) => self.account(name),
            None => Err(config("no K&H merchant account is configured")),
        }
    }

    /// The first account bound to `currency`.
    ///
    /// # Errors
    ///
    /// [`Error::Config`](crate::Error::Config) when none is.
    pub fn for_currency(&self, currency: Currency) -> Result<&Client> {
        self.order
            .iter()
            .map(|name| &self.clients[name])
            .find(|client| client.currency() == Some(currency))
            .ok_or_else(|| config(format!("no K&H merchant account is configured for {currency}")))
    }

    /// `payment/init` on the account of the request's currency, falling back to the default account.
    ///
    /// # Errors
    ///
    /// See [`Client::init`].
    pub async fn init(&self, request: &PaymentRequest) -> Result<PaymentResult> {
        let client = match self.for_currency(request.currency()) {
            Ok(client) => client,
            Err(_) => self.default_account()?,
        };
        client.init(request).await
    }

    /// Verifies a return callback for any configured account; one shared return URL works.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidSignature`](crate::Error::InvalidSignature),
    /// [`Error::InvalidResponse`](crate::Error::InvalidResponse) or
    /// [`Error::Config`](crate::Error::Config) when no account is configured.
    pub fn verify_return<I, K, V>(&self, params: I) -> Result<PaymentResult>
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: AsRef<str>,
    {
        if self.order.is_empty() {
            return Err(config("no K&H merchant account is configured"));
        }
        let keys: Vec<_> = self.order.iter().map(|name| self.clients[name].gateway_key()).collect();
        verify_return(params, &keys)
    }
}
