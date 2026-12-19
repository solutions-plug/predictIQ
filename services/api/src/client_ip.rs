//! client_ip.rs — Trusted-proxy IP extraction with spoofing prevention.
//!
//! Only trusts X-Forwarded-For / X-Real-IP when the direct peer address
//! falls within a configured set of trusted CIDR ranges.
//! If the peer is untrusted, the peer address is used directly.
//!
//! ## Multi-hop `X-Forwarded-For` resolution
//!
//! `X-Forwarded-For` may contain a comma-separated chain of hops, e.g.
//! `X-Forwarded-For: attacker-ip, real-proxy-ip`. Because the header is
//! client-controllable, a client can prepend a spoofed leading value. When the
//! direct peer is a trusted proxy, the *first* (left-most) entry is treated as
//! the originating client and is used for rate limiting and audit logging; the
//! remaining hops are ignored. When the direct peer is NOT trusted, the header
//! is discarded entirely and the peer address is used, so spoofed leading IPs
//! can never override the real client IP.

use std::net::IpAddr;
use std::str::FromStr;

/// Returns true if `ip` falls within any of the provided CIDR strings.
/// Supports both IPv4 (e.g. "10.0.0.0/8") and plain IPs as /32 or /128.
pub fn is_trusted_proxy(ip: &IpAddr, trusted_cidrs: &[String]) -> bool {
    for cidr in trusted_cidrs {
        if let Some((network, prefix)) = cidr.split_once('/') {
            if let (Ok(network_ip), Ok(prefix_len)) =
                (IpAddr::from_str(network), prefix.parse::<u8>())
            {
                if ip_in_cidr(ip, &network_ip, prefix_len) {
                    return true;
                }
            }
        } else if let Ok(plain) = IpAddr::from_str(cidr) {
            if ip == &plain {
                return true;
            }
        }
    }
    false
}

fn ip_in_cidr(ip: &IpAddr, network: &IpAddr, prefix_len: u8) -> bool {
    match (ip, network) {
        (IpAddr::V4(ip4), IpAddr::V4(net4)) => {
            if prefix_len > 32 {
                return false;
            }
            let mask = if prefix_len == 0 { 0u32 } else { !0u32 << (32 - prefix_len) };
            (u32::from(*ip4) & mask) == (u32::from(*net4) & mask)
        }
        (IpAddr::V6(ip6), IpAddr::V6(net6)) => {
            if prefix_len > 128 {
                return false;
            }
            let ip_bits = u128::from(*ip6);
            let net_bits = u128::from(*net6);
            let mask = if prefix_len == 0 { 0u128 } else { !0u128 << (128 - prefix_len) };
            (ip_bits & mask) == (net_bits & mask)
        }
        _ => false,
    }
}

/// Extract the real client IP from request headers, respecting trusted proxies.
///
/// - If `peer_addr` is within `trusted_cidrs`, use the first IP in
///   `x_forwarded_for`, falling back to `x_real_ip`, then `peer_addr`.
/// - If `peer_addr` is NOT trusted, return `peer_addr` directly (spoofing prevention).
pub fn extract_client_ip(
    peer_addr: &IpAddr,
    x_forwarded_for: Option<&str>,
    x_real_ip: Option<&str>,
    trusted_cidrs: &[String],
) -> IpAddr {
    if !is_trusted_proxy(peer_addr, trusted_cidrs) {
        return *peer_addr;
    }
    if let Some(xff) = x_forwarded_for {
        if let Some(first) = xff.split(',').next() {
            if let Ok(ip) = IpAddr::from_str(first.trim()) {
                return ip;
            }
        }
    }
    if let Some(xri) = x_real_ip {
        if let Ok(ip) = IpAddr::from_str(xri.trim()) {
            return ip;
        }
    }
    *peer_addr
}

/// Load trusted CIDR list from TRUSTED_PROXY_CIDRS env var (comma-separated).
/// Defaults to RFC 1918 private ranges + loopback if unset.
pub fn trusted_cidrs_from_env() -> Vec<String> {
    std::env::var("TRUSTED_PROXY_CIDRS")
        .ok()
        .map(|v| v.split(',').map(|s| s.trim().to_owned()).collect())
        .unwrap_or_else(|| {
            vec![
                "127.0.0.0/8".to_owned(),
                "10.0.0.0/8".to_owned(),
                "172.16.0.0/12".to_owned(),
                "192.168.0.0/16".to_owned(),
                "::1/128".to_owned(),
            ]
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    fn trusted() -> Vec<String> {
        vec!["10.0.0.0/8".to_owned(), "127.0.0.1/32".to_owned()]
    }

    #[test]
    fn trusted_proxy_xff_used() {
        let peer = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
        let ip = extract_client_ip(&peer, Some("203.0.113.5, 10.0.0.1"), None, &trusted());
        assert_eq!(ip, IpAddr::V4(Ipv4Addr::new(203, 0, 113, 5)));
    }

    #[test]
    fn untrusted_proxy_peer_used_directly() {
        let peer = IpAddr::V4(Ipv4Addr::new(1, 2, 3, 4));
        let ip = extract_client_ip(&peer, Some("203.0.113.5"), None, &trusted());
        assert_eq!(ip, peer);
    }

    #[test]
    fn falls_back_to_x_real_ip_when_no_xff() {
        let peer = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));
        let ip = extract_client_ip(&peer, None, Some("198.51.100.1"), &trusted());
        assert_eq!(ip, IpAddr::V4(Ipv4Addr::new(198, 51, 100, 1)));
    }

    #[test]
    fn falls_back_to_peer_when_all_headers_absent() {
        let peer = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));
        let ip = extract_client_ip(&peer, None, None, &trusted());
        assert_eq!(ip, peer);
    }

    #[test]
    fn ipv6_loopback_is_trusted() {
        let cidrs = vec!["::1/128".to_owned()];
        let peer = IpAddr::V6(Ipv6Addr::LOCALHOST);
        assert!(is_trusted_proxy(&peer, &cidrs));
    }

    #[test]
    fn invalid_xff_falls_through_to_peer() {
        let peer = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4));
        let ip = extract_client_ip(&peer, Some("not-an-ip"), None, &trusted());
        assert_eq!(ip, peer);
    }

    #[test]
    fn multi_hop_xff_selects_originating_client() {
        // A trusted proxy forwards a chain of hops. The left-most entry is the
        // originating client and must be selected for rate limiting / audit.
        let peer = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
        let ip = extract_client_ip(
            &peer,
            Some("203.0.113.7, 198.51.100.9, 10.0.0.1"),
            None,
            &trusted(),
        );
        assert_eq!(ip, IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7)));
    }

    #[test]
    fn multi_hop_xff_ignores_spoofed_leading_ip_from_untrusted_peer() {
        // An untrusted peer supplies a spoofed leading IP in a multi-hop header.
        // The header must be ignored entirely and the peer address used, so the
        // spoofed value cannot override the real client IP.
        let peer = IpAddr::V4(Ipv4Addr::new(1, 2, 3, 4));
        let ip = extract_client_ip(
            &peer,
            Some("203.0.113.7, 198.51.100.9"),
            Some("203.0.113.7"),
            &trusted(),
        );
        assert_eq!(ip, peer);
    }

    #[test]
    fn multi_hop_xff_whitespace_is_trimmed() {
        // Hops are commonly separated by ", " — surrounding whitespace on the
        // selected entry must not prevent parsing.
        let peer = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5));
        let ip = extract_client_ip(
            &peer,
            Some("  203.0.113.8  , 10.0.0.1"),
            None,
            &trusted(),
        );
        assert_eq!(ip, IpAddr::V4(Ipv4Addr::new(203, 0, 113, 8)));
    }

    #[test]
    fn single_xff_entry_from_configured_trusted_peer() {
        let cidrs = vec!["192.0.2.0/24".to_owned()];
        let peer = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 9));
        let ip = extract_client_ip(&peer, Some("203.0.113.50"), None, &cidrs);
        assert_eq!(ip, IpAddr::V4(Ipv4Addr::new(203, 0, 113, 50)));
    }

    #[test]
    fn untrusted_peer_cannot_inject_ip_with_empty_trust_list() {
        let peer = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
        let ip = extract_client_ip(&peer, Some("203.0.113.50"), Some("203.0.113.51"), &[]);
        assert_eq!(ip, peer);
    }

    #[test]
    fn trust_proxy_off_ignores_forwarded_headers() {
        // With no trusted proxies configured, forwarded headers must never be
        // honoured even when they contain well-formed IPs.
        let peer = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 10));
        let ip = extract_client_ip(
            &peer,
            Some("198.51.100.1, 198.51.100.2"),
            Some("198.51.100.3"),
            &[],
        );
        assert_eq!(ip, peer);
    }

    #[test]
    fn trust_proxy_off_ignores_forwarded_headers_for_ipv6_peer() {
        let peer = IpAddr::V6("2001:db8::1".parse().unwrap());
        let ip = extract_client_ip(&peer, Some("2001:db8::2"), Some("2001:db8::3"), &[]);
        assert_eq!(ip, peer);
    }

    #[test]
    fn empty_xff_falls_back_to_x_real_ip() {
        let peer = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 6));
        let ip = extract_client_ip(&peer, Some(""), Some("198.51.100.2"), &trusted());
        assert_eq!(ip, IpAddr::V4(Ipv4Addr::new(198, 51, 100, 2)));
    }

    #[test]
    fn empty_xff_and_x_real_ip_fall_back_to_peer() {
        let peer = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7));
        let ip = extract_client_ip(&peer, Some(""), Some(""), &trusted());
        assert_eq!(ip, peer);
    }

    #[test]
    fn malformed_xff_falls_back_to_x_real_ip() {
        let peer = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 8));
        let ip = extract_client_ip(&peer, Some("garbage, 10.0.0.1"), Some("198.51.100.3"), &trusted());
        assert_eq!(ip, IpAddr::V4(Ipv4Addr::new(198, 51, 100, 3)));
    }

    #[test]
    fn malformed_x_real_ip_falls_back_to_peer() {
        let peer = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9));
        let ip = extract_client_ip(&peer, None, Some("not-an-ip"), &trusted());
        assert_eq!(ip, peer);
    }

    #[test]
    fn ipv6_xff_from_trusted_proxy_is_extracted() {
        let cidrs = vec!["::1/128".to_owned()];
        let peer = IpAddr::V6(Ipv6Addr::LOCALHOST);
        let ip = extract_client_ip(&peer, Some("2001:db8::42, ::1"), None, &cidrs);
        assert_eq!(ip, IpAddr::V6("2001:db8::42".parse().unwrap()));
    }

    #[test]
    fn ipv6_x_real_ip_from_trusted_proxy_is_extracted() {
        let cidrs = vec!["::1/128".to_owned()];
        let peer = IpAddr::V6(Ipv6Addr::LOCALHOST);
        let ip = extract_client_ip(&peer, None, Some("2001:db8::43"), &cidrs);
        assert_eq!(ip, IpAddr::V6("2001:db8::43".parse().unwrap()));
    }

    #[test]
    fn ipv6_cidr_matching_respects_prefix_length() {
        let cidrs = vec!["2001:db8::/32".to_owned()];
        assert!(is_trusted_proxy(&IpAddr::V6("2001:db8::1".parse().unwrap()), &cidrs));
        assert!(!is_trusted_proxy(&IpAddr::V6("2001:db9::1".parse().unwrap()), &cidrs));
    }

    #[test]
    fn ipv4_cidr_matching_respects_prefix_length() {
        let cidrs = vec!["172.16.0.0/12".to_owned()];
        assert!(is_trusted_proxy(&IpAddr::V4(Ipv4Addr::new(172, 31, 255, 254)), &cidrs));
        assert!(!is_trusted_proxy(&IpAddr::V4(Ipv4Addr::new(172, 32, 0, 1)), &cidrs));
    }

    #[test]
    fn plain_ip_entry_matches_exact_address_only() {
        let cidrs = vec!["192.0.2.7".to_owned()];
        assert!(is_trusted_proxy(&IpAddr::V4(Ipv4Addr::new(192, 0, 2, 7)), &cidrs));
        assert!(!is_trusted_proxy(&IpAddr::V4(Ipv4Addr::new(192, 0, 2, 8)), &cidrs));
    }

    #[test]
    fn invalid_cidr_entries_are_ignored() {
        let cidrs = vec![
            "not-a-cidr".to_owned(),
            "10.0.0.0/99".to_owned(),
            "::1/129".to_owned(),
            "10.0.0.0/8".to_owned(),
        ];
        assert!(is_trusted_proxy(&IpAddr::V4(Ipv4Addr::new(10, 1, 2, 3)), &cidrs));
        assert!(!is_trusted_proxy(&IpAddr::V4(Ipv4Addr::new(11, 1, 2, 3)), &cidrs));
    }

    #[test]
    fn mixed_family_cidr_does_not_match() {
        let cidrs = vec!["10.0.0.0/8".to_owned()];
        assert!(!is_trusted_proxy(&IpAddr::V6("::1".parse().unwrap()), &cidrs));
    }
}
