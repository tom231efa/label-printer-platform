use anyhow::{Context, Result, ensure};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Environment variable listing trusted reverse-proxy IPs, CIDR ranges, or `private_ranges`
/// (comma-separated).
pub const ENV_TRUSTED_PROXIES: &str = "LP_TRUSTED_PROXIES";
const MAX_TRUSTED_PROXIES: usize = 64;
const ERR_INVALID_TRUSTED_PROXIES: &str =
    "LP_TRUSTED_PROXIES 格式无效，请填写逗号分隔的 IP、CIDR 网段或 private_ranges";

/// Single IP address or CIDR network accepted in `LP_TRUSTED_PROXIES`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpCidr {
    V4 {
        network: u32,
        mask: u32,
        prefix: u8,
    },
    V6 {
        network: u128,
        mask: u128,
        prefix: u8,
    },
}

impl IpCidr {
    const fn from_v4(addr: Ipv4Addr, prefix: u8) -> Self {
        let mask = u32::MAX << (32 - prefix);
        let raw = u32::from_be_bytes(addr.octets());
        Self::V4 {
            network: raw & mask,
            mask,
            prefix,
        }
    }

    const fn from_v6(addr: Ipv6Addr, prefix: u8) -> Self {
        let mask = u128::MAX << (128 - prefix);
        let raw = u128::from_be_bytes(addr.octets());
        Self::V6 {
            network: raw & mask,
            mask,
            prefix,
        }
    }

    pub fn parse(token: &str) -> Result<Self> {
        let token = token.trim();
        ensure!(!token.is_empty(), ERR_INVALID_TRUSTED_PROXIES);
        if let Some((ip_part, prefix_part)) = token.split_once('/') {
            let ip: IpAddr = ip_part
                .trim()
                .parse()
                .context(ERR_INVALID_TRUSTED_PROXIES)?;
            let prefix: u8 = prefix_part
                .trim()
                .parse()
                .context(ERR_INVALID_TRUSTED_PROXIES)?;
            match ip {
                IpAddr::V4(v4) => {
                    ensure!((1..=32).contains(&prefix), ERR_INVALID_TRUSTED_PROXIES);
                    Ok(Self::from_v4(v4, prefix))
                }
                IpAddr::V6(v6) => {
                    if let Some(v4) = v6.to_ipv4_mapped() {
                        ensure!((97..=128).contains(&prefix), ERR_INVALID_TRUSTED_PROXIES);
                        return Ok(Self::from_v4(v4, prefix - 96));
                    }
                    ensure!((1..=128).contains(&prefix), ERR_INVALID_TRUSTED_PROXIES);
                    Ok(Self::from_v6(v6, prefix))
                }
            }
        } else {
            let ip: IpAddr = token.parse().context(ERR_INVALID_TRUSTED_PROXIES)?;
            match ip.to_canonical() {
                IpAddr::V4(v4) => Ok(Self::from_v4(v4, 32)),
                IpAddr::V6(v6) => Ok(Self::from_v6(v6, 128)),
            }
        }
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        match (*self, ip.to_canonical()) {
            (Self::V4 { network, mask, .. }, IpAddr::V4(v4)) => (u32::from(v4) & mask) == network,
            (Self::V6 { network, mask, .. }, IpAddr::V6(v6)) => (u128::from(v6) & mask) == network,
            _ => false,
        }
    }
}

/// Built-in `private_ranges` expansion: loopback plus RFC 1918 IPv4 and RFC 4193 IPv6 ULA ranges.
const PRIVATE_RANGES: [IpCidr; 6] = [
    IpCidr::from_v4(Ipv4Addr::new(127, 0, 0, 0), 8),
    IpCidr::from_v4(Ipv4Addr::new(10, 0, 0, 0), 8),
    IpCidr::from_v4(Ipv4Addr::new(172, 16, 0, 0), 12),
    IpCidr::from_v4(Ipv4Addr::new(192, 168, 0, 0), 16),
    IpCidr::from_v6(Ipv6Addr::LOCALHOST, 128),
    IpCidr::from_v6(Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0), 7),
];

/// Configured set of trusted reverse proxies whose `X-Forwarded-For` header may be inspected.
/// Empty by default (never trusts any forwarding header).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrustedProxies {
    entries: Vec<IpCidr>,
}

impl TrustedProxies {
    pub fn parse(value: Option<&str>) -> Result<Self> {
        let Some(raw) = value.map(str::trim).filter(|v| !v.is_empty()) else {
            return Ok(Self::default());
        };
        let mut entries = Vec::new();
        for part in raw.split(',') {
            let token = part.trim();
            ensure!(!token.is_empty(), ERR_INVALID_TRUSTED_PROXIES);
            if token.eq_ignore_ascii_case("private_ranges") {
                ensure!(
                    entries.len() + PRIVATE_RANGES.len() <= MAX_TRUSTED_PROXIES,
                    ERR_INVALID_TRUSTED_PROXIES
                );
                entries.extend_from_slice(&PRIVATE_RANGES);
            } else {
                ensure!(
                    entries.len() < MAX_TRUSTED_PROXIES,
                    ERR_INVALID_TRUSTED_PROXIES
                );
                entries.push(IpCidr::parse(token)?);
            }
        }
        Ok(Self { entries })
    }

    pub fn load() -> Result<Self> {
        Self::parse(std::env::var(ENV_TRUSTED_PROXIES).ok().as_deref())
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[IpCidr] {
        &self.entries
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        let canonical = ip.to_canonical();
        self.entries.iter().any(|cidr| cidr.contains(canonical))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_empty_single_ips_cidrs_and_private_ranges_with_canonical_matching() {
        assert!(TrustedProxies::parse(None).unwrap().is_empty());
        assert!(TrustedProxies::parse(Some("  \t ")).unwrap().is_empty());

        let proxies =
            TrustedProxies::parse(Some("127.0.0.1, ::1, 192.0.2.0/24, 2001:db8:1::/48")).unwrap();
        assert_eq!(proxies.entries().len(), 4);
        assert!(proxies.contains(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert!(proxies.contains(IpAddr::V6(Ipv6Addr::LOCALHOST)));
        assert!(proxies.contains(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2))));
        assert!(proxies.contains(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 254))));
        assert!(!proxies.contains(IpAddr::V4(Ipv4Addr::new(192, 0, 3, 1))));
        assert!(!proxies.contains(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 10))));
        // IPv4-mapped IPv6 peer matches the IPv4 CIDR after canonicalization.
        assert!(proxies.contains("::ffff:192.0.2.2".parse().unwrap()));
        // IPv6 subnet matches 2001:db8:1::/48, sibling /48 does not.
        assert!(proxies.contains("2001:db8:1::1".parse().unwrap()));
        assert!(!proxies.contains("2001:db8:2::1".parse().unwrap()));

        // IPv4-mapped IPv6 entry normalizes cleanly to IPv4 CIDR.
        let mapped = TrustedProxies::parse(Some("::ffff:198.51.100.0/120")).unwrap();
        assert!(mapped.contains(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 42))));
        assert!(!mapped.contains(IpAddr::V4(Ipv4Addr::new(198, 51, 101, 1))));

        // Built-in `private_ranges` covers loopback, RFC 1918, and RFC 4193 ULA only.
        let privs = TrustedProxies::parse(Some("private_ranges")).unwrap();
        assert!(privs.contains(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert!(privs.contains(IpAddr::V6(Ipv6Addr::LOCALHOST)));
        assert!(privs.contains(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2))));
        assert!(privs.contains(IpAddr::V4(Ipv4Addr::new(172, 18, 0, 2))));
        assert!(privs.contains(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 2))));
        assert!(privs.contains(IpAddr::V6(Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 2))));
        assert!(!privs.contains(IpAddr::V4(Ipv4Addr::new(172, 32, 0, 1))));
        assert!(!privs.contains(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 10))));
        assert!(!privs.contains("2001:db8::1".parse().unwrap()));
    }

    #[test]
    fn rejects_invalid_or_overbroad_proxy_entries() {
        for bad in [
            "0.0.0.0/0",
            "::/0",
            "192.0.2.0/33",
            "2001:db8::/129",
            "::ffff:198.51.100.0/96",
            "not-an-ip",
            "127.0.0.1,,192.0.2.1",
            "127.0.0.1,",
            "127.0.0.1/abc",
            "127.0.0.1:8080",
            "gateway.local",
        ] {
            assert!(TrustedProxies::parse(Some(bad)).is_err(), "{bad}");
        }
        let too_many = (0..65)
            .map(|i| format!("192.0.2.{i}"))
            .collect::<Vec<_>>()
            .join(",");
        assert!(TrustedProxies::parse(Some(&too_many)).is_err());
    }
}
