//! Talking to GGG's trade site and poe.ninja: the clients, the header-driven
//! rate limiter and the caches.

#![forbid(unsafe_code)]

pub mod account;
pub mod cache;
pub mod claude;
pub mod coe;
pub mod error;
pub mod exceptional;
pub mod http;
pub mod live;
pub mod neversink;
pub mod ninja;
pub mod pob_copy;
pub mod pob_share;
pub mod pricer;
pub mod rate_limit;
pub mod report;
pub mod trade;
pub mod update;

pub use error::NetError;
pub use ninja::NinjaClient;
pub use pricer::{Check, Endpoints, LootFilterPrices, Pricer};
pub use trade::{HttpTradeClient, TradeClient};

use pricer_core::config::is_valid_contact;

/// The app's version, sent in the User-Agent.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The User-Agent every request sends: `poe2-pricer/<version> (contact: <email>)`.
/// Refused without a usable contact email, so no request goes out unidentified.
pub fn user_agent(contact_email: &str) -> Result<String, NetError> {
    let email = contact_email.trim();
    if !is_valid_contact(email) {
        return Err(NetError::NoContact);
    }
    Ok(format!("poe2-pricer/{VERSION} (contact: {email})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_user_agent_names_the_app_its_version_and_contact() {
        assert_eq!(
            user_agent(" me@example.com").unwrap(),
            format!("poe2-pricer/{VERSION} (contact: me@example.com)")
        );
    }

    #[test]
    fn no_user_agent_without_a_contact() {
        assert_eq!(user_agent(""), Err(NetError::NoContact));
        assert_eq!(user_agent("nobody"), Err(NetError::NoContact));
    }
}
