use std::str::FromStr;

use edm_core::routing::RequestOverride;
use edm_core::security::{
    is_private_or_loopback_host, validate_redirect_target, SafeDnsResolver,
};
use reqwest::dns::{Name, Resolve};
use url::Url;

#[test]
fn private_and_loopback_host_blocks_bypass_variants() {
    for host in [
        "localhost",
        "localhost.",
        "sub.localhost",
        "metadata.google.internal",
        "metadata.google.internal.",
        "100.64.0.1",
        "100.127.255.254",
        "127.0.0.1",
        "::1",
        "::ffff:127.0.0.1",
        "::ffff:169.254.169.254",
        "169.254.169.254",
        "10.0.0.5",
        "192.168.1.10",
        "224.0.0.1",
        "0.0.0.0",
    ] {
        assert!(
            is_private_or_loopback_host(host),
            "Expected '{host}' to be blocked"
        );
    }

    for host in ["example.com", "8.8.8.8", "1.1.1.1", "100.128.0.1"] {
        assert!(
            !is_private_or_loopback_host(host),
            "Expected '{host}' to be allowed"
        );
    }
}

#[tokio::test]
async fn safe_dns_resolver_rejects_private_hosts() {
    let resolver = SafeDnsResolver {
        allow_loopback: false,
    };
    for host in [
        "localhost.",
        "metadata.google.internal.",
        "100.64.0.1",
        "::ffff:127.0.0.1",
    ] {
        let name = Name::from_str(host).expect("valid dns name");
        let res = resolver.resolve(name).await;
        assert!(res.is_err(), "Expected SafeDnsResolver to reject '{host}'");
    }
}

#[test]
fn validate_redirect_target_blocks_downgrade_and_ssrf() {
    let start = Url::parse("https://cdn.example.com/file.zip").unwrap();
    let downgrade = Url::parse("http://cdn.example.com/file.zip").unwrap();
    assert!(validate_redirect_target(&start, &downgrade, false).is_err());

    let loopback = Url::parse("https://127.0.0.1/secret").unwrap();
    assert!(validate_redirect_target(&start, &loopback, false).is_err());

    let cgnat = Url::parse("https://100.64.0.5/internal").unwrap();
    assert!(validate_redirect_target(&start, &cgnat, false).is_err());

    let ok_mirror = Url::parse("https://mirror.example.org/file.zip").unwrap();
    assert!(validate_redirect_target(&start, &ok_mirror, false).is_ok());
}

#[test]
fn request_override_rejects_private_ssrf_targets() {
    let ov = RequestOverride {
        url: Some("http://169.254.169.254/latest/meta-data".into()),
        headers: vec![],
        proxy_url: None,
    };
    assert!(ov.validate().is_err());

    let ov_loop = RequestOverride {
        url: Some("http://127.0.0.1:8080/internal".into()),
        headers: vec![],
        proxy_url: None,
    };
    assert!(ov_loop.validate().is_err());

    let ov_ok = RequestOverride {
        url: Some("https://cdn.example.com/file.bin".into()),
        headers: vec![("Referer".into(), "https://example.com".into())],
        proxy_url: None,
    };
    assert!(ov_ok.validate().is_ok());
}
