//! Where a request comes from. The sign-in counts wrong passwords by it, and the photos are only for addresses on a list,
//! so nobody may be able to name another one.
//!
//! ```text
//! caller -> Cloudflare -> Traefik -> this server
//! ```
//!
//! Each of them notes who called it, so the chain is read from our end. The framework follows it through [`OUR_NETWORKS`].
//! The first address behind them is the caller, or it is Cloudflare, which names the caller in a header of its own. What
//! stands further away is the caller's own word, and is not read. So it does not matter whether Traefik trusts
//! Cloudflare, and nothing has to be set.
//!
//! One way to lie is left. Programs of anybody can run at Cloudflare, and one that knows the address of our server can
//! call it directly and name whomever it likes. Only Traefik can tell those from our own zone, by a client certificate
//! (Cloudflare calls this Authenticated Origin Pulls).

use std::net::IpAddr;
use std::sync::LazyLock;

use ipnet::IpNet;
use laravel::prelude::*;

/// Where Traefik calls us from. No caller from outside has such an address. Cloudflare's networks do not belong here:
/// programs that run there call from them too, and the framework would then go on to what such a caller claims.
pub const OUR_NETWORKS: [&str; 8] = [
    "10.0.0.0/8",
    "127.0.0.0/8",
    "169.254.0.0/16",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "::1/128",
    "fc00::/7",
    "fe80::/10",
];

/// As Cloudflare publishes them at <https://www.cloudflare.com/ips/>. It says long before when one is added. Callers
/// who come through one that is missing here all count as one.
static CLOUDFLARE: LazyLock<Vec<IpNet>> = LazyLock::new(|| {
    let networks = "173.245.48.0/20 103.21.244.0/22 103.22.200.0/22 103.31.4.0/22 141.101.64.0/18 108.162.192.0/18 \
         190.93.240.0/20 188.114.96.0/20 197.234.240.0/22 198.41.128.0/17 162.158.0.0/15 104.16.0.0/13 \
         104.24.0.0/14 172.64.0.0/13 131.0.72.0/22 2400:cb00::/32 2606:4700::/32 2803:f800::/32 2405:b500::/32 \
         2405:8100::/32 2a06:98c0::/29 2c0f:f248::/32";
    let networks = networks.split(' ').map(|network| network.parse().expect("a network"));
    networks.collect()
});
const NAMED_BY_CLOUDFLARE: &str = "cf-connecting-ip";

/// The address of the caller.
pub fn address(request: &Request) -> IpAddr {
    let address = request.ip().to_canonical();
    if !CLOUDFLARE.iter().any(|network| network.contains(&address)) {
        return address;
    }
    let named = request.header(NAMED_BY_CLOUDFLARE);
    let named = named.and_then(|named| named.trim().parse::<IpAddr>().ok());
    named.map_or(address, |named| named.to_canonical())
}

/// What a caller cannot easily change: the address, or in IPv6 the network, because each caller gets a whole one with more
/// addresses than there are passwords to try.
pub fn network(request: &Request) -> String {
    match address(request) {
        IpAddr::V4(address) => address.to_string(),
        IpAddr::V6(address) => {
            let network = IpNet::new(address.into(), 64).expect("an address has 128 bits");
            network.trunc().to_string()
        }
    }
}
