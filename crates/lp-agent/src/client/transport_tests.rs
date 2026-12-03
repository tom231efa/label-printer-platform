use super::*;
use anyhow::anyhow;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[test]
fn accepts_plain_http_for_loopback_private_and_link_local_literals() {
    let allowed = [
        // Loopback
        "http://127.0.0.1:18088",
        "http://127.0.0.2:8080",
        "http://localhost:18088",
        "http://LOCALHOST.:18088",
        "http://[::1]:18088",
        "http://[::ffff:127.0.0.1]:18088",
        // RFC 1918 private IPv4
        "http://10.0.0.1:18088",
        "http://10.255.255.254:80",
        "http://172.16.0.1:18088",
        "http://172.31.255.254:18088",
        "http://192.168.0.1:18088",
        "http://192.168.255.254:18088",
        // RFC 3927 IPv4 link-local
        "http://169.254.1.10:18088",
        "http://169.254.254.254:18088",
        // IPv4-mapped IPv6 private & link-local
        "http://[::ffff:10.1.2.3]:18088",
        "http://[::ffff:172.16.5.6]:18088",
        "http://[::ffff:192.168.1.20]:18088",
        "http://[::ffff:169.254.10.20]:18088",
        // RFC 4193 IPv6 ULA (fc00::/7)
        "http://[fc00::1]:18088",
        "http://[fd12:3456:789a::1]:18088",
        // RFC 4291 IPv6 link-local (fe80::/10)
        "http://[fe80::1]:18088",
        "http://[febf::1234]:18088",
    ];
    for raw in allowed {
        let parsed = normalize_server_url_with_resolver(raw, false, |_, _| {
            panic!("literal IP or localhost must not invoke DNS resolver: {raw}")
        });
        assert!(parsed.is_ok(), "expected plain HTTP allowed for {raw}");
    }
}

#[test]
fn rejects_plain_http_for_public_unspecified_cgnat_and_boundary_ips() {
    let rejected = [
        // RFC 5737 documentation / public ranges
        "http://192.0.2.10:18088",
        "http://198.51.100.10:18088",
        "http://203.0.113.10:18088",
        // Public IPv4 and boundaries just outside RFC 1918
        "http://172.15.255.255:18088",
        "http://172.32.0.1:18088",
        "http://192.167.255.255:18088",
        "http://192.169.0.1:18088",
        "http://11.0.0.1:18088",
        // Unspecified & RFC 6598 CGNAT (not auto-accepted without explicit override)
        "http://0.0.0.0:18088",
        "http://100.64.0.1:18088",
        // Public IPv6, unspecified IPv6, and mapped public IPv4
        "http://[::]:18088",
        "http://[2001:db8::1]:18088",
        "http://[fe00::1]:18088",
        "http://[fec0::1]:18088",
        "http://[::ffff:192.0.2.10]:18088",
    ];
    for raw in rejected {
        let res = normalize_server_url_with_resolver(raw, false, |_, _| {
            panic!("rejected literal IP must not invoke DNS resolver: {raw}")
        });
        assert!(res.is_err(), "expected plain HTTP rejected for {raw}");

        // Explicit `--allow-insecure-lan` override still works for admin-approved setups.
        assert!(
            normalize_server_url_with_resolver(raw, true, |_, _| Ok(vec![])).is_ok(),
            "expected explicit override accepted for {raw}"
        );

        // HTTPS is always accepted for public hosts.
        let https = raw.replacen("http://", "https://", 1);
        assert!(
            normalize_server_url_with_resolver(&https, false, |_, _| Ok(vec![])).is_ok(),
            "expected HTTPS allowed for {https}"
        );
    }
}

#[test]
fn plain_http_domain_requires_all_resolved_ips_to_be_private_or_loopback() {
    // Domain resolving exclusively to RFC 1918 / ULA / link-local -> allowed.
    let ok = normalize_server_url_with_resolver("http://print.lan:18088", false, |host, port| {
        assert_eq!(host, "print.lan");
        assert_eq!(port, 18088);
        Ok(vec![
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50)),
            IpAddr::V6("fd00::50".parse::<Ipv6Addr>().unwrap()),
        ])
    });
    assert!(ok.is_ok());

    // Domain resolving to a mix of private and public IPs -> rejected (fail-closed).
    let mixed = normalize_server_url_with_resolver("http://dual.example.test", false, |_, _| {
        Ok(vec![
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)),
            IpAddr::V4(Ipv4Addr::new(198, 51, 100, 5)),
        ])
    });
    assert!(mixed.is_err());

    // Domain resolving only to public IP -> rejected.
    let public = normalize_server_url_with_resolver("http://labels.example.test", false, |_, _| {
        Ok(vec![IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9))])
    });
    assert!(public.is_err());

    // Domain returning empty answer or DNS failure -> rejected (fail-closed).
    assert!(
        normalize_server_url_with_resolver("http://empty.example.test", false, |_, _| Ok(vec![]))
            .is_err()
    );
    assert!(
        normalize_server_url_with_resolver("http://fail.example.test", false, |_, _| {
            Err(anyhow!("nxdomain"))
        })
        .is_err()
    );

    // Runtime validation rejects public IP literals immediately, but allows domain names so
    // boot-time DNS outages defer cleanly to the reconnect loop.
    assert!(validate_server_url_for_runtime("http://192.0.2.10:18088", false).is_err());
    assert!(validate_server_url_for_runtime("http://192.168.1.10:18088", false).is_ok());
    assert!(validate_server_url_for_runtime("http://print.lan:18088", false).is_ok());
}
