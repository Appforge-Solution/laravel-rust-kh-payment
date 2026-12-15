//! Gateway hosts and the bundled official K&H public keys.

/// Official K&H sandbox gateway public key (`mips_pay.sandbox.khpos.hu.pub`).
pub const SANDBOX_PUBLIC_KEY: &str = include_str!("../keys/sandbox.pub");
/// Official K&H production gateway public key (`mips_pay.khpos.hu.pub`).
pub const PRODUCTION_PUBLIC_KEY: &str = include_str!("../keys/production.pub");
/// eAPI v1.0 base URL of the integration environment.
pub const SANDBOX_URL: &str = "https://api.sandbox.khpos.hu/api/v1.0";
/// eAPI v1.0 base URL of the live environment.
pub const PRODUCTION_URL: &str = "https://api.khpos.hu/api/v1.0";

/// Selects the gateway host and the bundled gateway public key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Environment {
    /// `api.sandbox.khpos.hu` (default).
    #[default]
    Sandbox,
    /// `api.khpos.hu`.
    Production,
}

impl Environment {
    /// The environment for a `sandbox` flag.
    #[must_use]
    pub fn from_sandbox(sandbox: bool) -> Self {
        if sandbox { Self::Sandbox } else { Self::Production }
    }

    /// The eAPI v1.0 base URL.
    #[must_use]
    pub fn base_url(self) -> &'static str {
        match self {
            Self::Sandbox => SANDBOX_URL,
            Self::Production => PRODUCTION_URL,
        }
    }

    /// The bundled K&H gateway public key in PEM form.
    #[must_use]
    pub fn public_key_pem(self) -> &'static str {
        match self {
            Self::Sandbox => SANDBOX_PUBLIC_KEY,
            Self::Production => PRODUCTION_PUBLIC_KEY,
        }
    }
}

impl std::fmt::Display for Environment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Sandbox => "sandbox",
            Self::Production => "production",
        })
    }
}
