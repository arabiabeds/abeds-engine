//! Where a client may send us.
//!
//! A client chooses the address, and our server calls it. Without a limit a client could have it call our
//! own network: a database, or the page of the cloud provider that hands out keys. So only public addresses
//! are called.
//!
//! The rule is applied twice, by the same code. When a client subscribes, so that it learns of the mistake.
//! And at every connection, because a name can point somewhere else by then.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use laravel::http::client::reqwest::dns::{Addrs, Name, Resolve, Resolving};
use url::{Host, ParseError, Url};

const MAX_LENGTH: usize = 2048;
const LOOKUP_PATIENCE: Duration = Duration::from_secs(10);

/// Why an address is refused, in words for the client.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("url is required")]
    Missing,
    #[error("url is longer than {MAX_LENGTH} characters")]
    TooLong,
    #[error("url is not a valid URL")]
    Unreadable,
    #[error("url must use https")]
    NotHttps,
    #[error("url has no host")]
    NoHost,
    #[error("url must not carry credentials")]
    Credentials,
    #[error("url must not carry a fragment")]
    Fragment,
    #[error("url host {0:?} does not resolve")]
    Unknown(String),
    #[error("the webhook URL resolves to a private, loopback, link-local or reserved address")]
    NotPublic,
}

/// How names become addresses, and which of those may be called.
#[derive(Clone)]
pub struct Network {
    names: Arc<dyn Resolve>,
    may_call: fn(IpAddr) -> bool,
}

impl Network {
    /// The names of the system, and public addresses only.
    #[must_use]
    pub fn public() -> Self {
        Self::new(Arc::new(SystemNames), is_public)
    }

    /// Another network, for a test that must not leave this machine.
    #[must_use]
    pub fn new(names: Arc<dyn Resolve>, may_call: fn(IpAddr) -> bool) -> Self {
        Self { names, may_call }
    }

    pub(crate) async fn check(&self, url: &str) -> Result<(), Refusal> {
        if url.is_empty() {
            return Err(Refusal::Missing);
        }
        if url.len() > MAX_LENGTH {
            return Err(Refusal::TooLong);
        }
        // The parser would drop a tab or a newline, and what is stored is the text of the client.
        if url.chars().any(char::is_control) {
            return Err(Refusal::Unreadable);
        }
        let text = url;
        let url = match Url::parse(url) {
            Ok(url) => url,
            Err(ParseError::RelativeUrlWithoutBase) => return Err(Refusal::NotHttps),
            Err(ParseError::EmptyHost) => return Err(Refusal::NoHost),
            Err(_) => return Err(Refusal::Unreadable),
        };
        if url.scheme() != "https" {
            return Err(Refusal::NotHttps);
        }
        // Where the host is missing, the parser takes the beginning of the path for one, as a browser does.
        let host = text["https:".len()..].strip_prefix("//").unwrap_or_default();
        if host.starts_with(['/', '\\']) || host.is_empty() {
            return Err(Refusal::NoHost);
        }
        // The parser leaves a broken escape as it is, and other programs refuse the whole address.
        let is_escape = |rest: &str| rest.len() >= 2 && rest.bytes().take(2).all(|byte| byte.is_ascii_hexdigit());
        if !url.path().split('%').skip(1).all(is_escape) {
            return Err(Refusal::Unreadable);
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(Refusal::Credentials);
        }
        if url.fragment().is_some_and(|fragment| !fragment.is_empty()) {
            return Err(Refusal::Fragment);
        }
        self.check_literal(&url)?;
        let Some(Host::Domain(host)) = url.host() else {
            return Ok(());
        };
        let unknown = || Refusal::Unknown(host.to_owned());
        let addresses = self.names.resolve(host.parse().map_err(|_| unknown())?);
        let addresses = tokio::time::timeout(LOOKUP_PATIENCE, addresses).await;
        let mut addresses = addresses.map_err(|_| unknown())?.map_err(|_| unknown())?.peekable();
        if addresses.peek().is_none() {
            return Err(unknown());
        }
        match addresses.all(|address| (self.may_call)(address.ip())) {
            true => Ok(()),
            false => Err(Refusal::NotPublic),
        }
    }

    /// Refuses an address that stands in the URL itself. No name is looked up for one, so nothing else would
    /// look at it on the way to a connection.
    pub fn check_literal(&self, url: &Url) -> Result<(), Refusal> {
        let address = match url.host() {
            Some(Host::Ipv4(address)) => IpAddr::V4(address),
            Some(Host::Ipv6(address)) => IpAddr::V6(address),
            _ => return Ok(()),
        };
        match (self.may_call)(address) {
            true => Ok(()),
            false => Err(Refusal::NotPublic),
        }
    }
}

/// For the HTTP client, which connects to nothing but what this gives it.
impl Resolve for Network {
    fn resolve(&self, name: Name) -> Resolving {
        let (addresses, may_call) = (self.names.resolve(name), self.may_call);
        Box::pin(async move {
            let addresses: Vec<SocketAddr> = addresses.await?.collect();
            if !addresses.iter().all(|address| may_call(address.ip())) {
                return Err(Refusal::NotPublic.into());
            }
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

struct SystemNames;

impl Resolve for SystemNames {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let addresses = tokio::net::lookup_host((name.as_str(), 0)).await?;
            Ok(Box::new(addresses.collect::<Vec<_>>().into_iter()) as Addrs)
        })
    }
}

/// What the standard library has no stable question for: networks that belong to nobody, to the provider or
/// to documentation. The two NAT64 networks can hold any IPv4 address, private ones included.
const RESERVED_V4: [(Ipv4Addr, u32); 8] = [
    (Ipv4Addr::new(0, 0, 0, 0), 8),
    (Ipv4Addr::new(100, 64, 0, 0), 10),
    (Ipv4Addr::new(192, 0, 0, 0), 24),
    (Ipv4Addr::new(192, 0, 2, 0), 24),
    (Ipv4Addr::new(198, 18, 0, 0), 15),
    (Ipv4Addr::new(198, 51, 100, 0), 24),
    (Ipv4Addr::new(203, 0, 113, 0), 24),
    (Ipv4Addr::new(240, 0, 0, 0), 4),
];
const RESERVED_V6: [(Ipv6Addr, u32); 4] = [
    (Ipv6Addr::new(0x64, 0xff9b, 0, 0, 0, 0, 0, 0), 96),
    (Ipv6Addr::new(0x64, 0xff9b, 1, 0, 0, 0, 0, 0), 48),
    (Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0), 32),
    (Ipv6Addr::new(0x100, 0, 0, 0, 0, 0, 0, 0), 64),
];

/// Whether an address is somewhere outside, where a client may send us. An IPv4 address in the form of an
/// IPv6 one counts as what it is.
#[must_use]
pub fn is_public(address: IpAddr) -> bool {
    match address.to_canonical() {
        IpAddr::V4(address) => {
            let is_reserved = RESERVED_V4.iter().any(|&(network, bits)| {
                let shift = 32 - bits;
                u32::from(address) >> shift == u32::from(network) >> shift
            });
            !(address.is_loopback()
                || address.is_private()
                || address.is_link_local()
                || address.is_multicast()
                || is_reserved)
        }
        IpAddr::V6(address) => {
            let is_reserved = RESERVED_V6.iter().any(|&(network, bits)| {
                let shift = 128 - bits;
                u128::from(address) >> shift == u128::from(network) >> shift
            });
            !(address.is_loopback()
                || address.is_unspecified()
                || address.is_unique_local()
                || address.is_unicast_link_local()
                || address.is_multicast()
                || is_reserved)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_own_network_is_not_public() {
        let inside = [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "0.0.0.0",
            "0.1.2.3",
            "100.64.0.1",
            "100.127.255.255",
            "192.0.0.8",
            "192.0.2.1",
            "198.18.0.1",
            "198.19.255.255",
            "198.51.100.7",
            "203.0.113.9",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fc00::1",
            "fd00:ec2::254",
            "fe80::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "64:ff9b::a00:1",
            "64:ff9b:1::1",
            "2001:db8::1",
            "100::1",
        ];
        for address in inside {
            assert!(!is_public(address.parse().unwrap()), "{address}");
        }
        let outside = [
            "8.8.8.8",
            "1.1.1.1",
            "100.63.255.255",
            "100.128.0.1",
            "172.32.0.1",
            "192.0.1.1",
            "198.20.0.1",
            "223.255.255.255",
            "::ffff:8.8.8.8",
            "2606:4700::1111",
            "2001:db9::1",
            "64:ff9c::1",
        ];
        for address in outside {
            assert!(is_public(address.parse().unwrap()), "{address}");
        }
    }
}
