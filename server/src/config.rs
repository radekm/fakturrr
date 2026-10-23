//! Konfigurace serveru ze souboru `Config.json`.

use std::{net::ToSocketAddrs, path::PathBuf};

use anyhow::{Context, anyhow};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub server: ServerConfig,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerConfig {
    /// Adresa, na které server poslouchá, např. `localhost:5000`.
    pub address: String,
    /// Složka se zkompilovaným klientem.
    pub wwwroot: PathBuf,
}

impl Config {
    pub fn validate(&self) -> anyhow::Result<()> {
        let address = self.server.address.trim();
        if address.is_empty() {
            return Err(anyhow!("Config: server.address must not be empty"));
        }

        // Ověří tvar host:port a že jde host přeložit na adresu.
        let mut resolved = address.to_socket_addrs().with_context(|| {
            format!("Config: server.address '{address}' is not a valid host:port")
        })?;
        if resolved.next().is_none() {
            return Err(anyhow!(
                "Config: server.address '{address}' did not resolve to any address"
            ));
        }

        if self.server.wwwroot.as_os_str().is_empty() {
            return Err(anyhow!("Config: server.wwwroot must not be empty"));
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Config {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn accepts_valid_config() {
        let config =
            parse(r#"{"server": {"address": "localhost:5000", "wwwroot": "client/dist"}}"#);
        config.validate().unwrap();
    }

    #[test]
    fn rejects_address_without_port() {
        let config = parse(r#"{"server": {"address": "localhost", "wwwroot": "client/dist"}}"#);
        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_unknown_fields() {
        let result: Result<Config, _> = serde_json::from_str(
            r#"{"server": {"address": "localhost:5000", "wwwroot": "client/dist", "db": "x"}}"#,
        );
        assert!(result.is_err());
    }
}
