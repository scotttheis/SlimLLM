use super::local_base_url;

#[test]
fn base_url_uses_loopback_for_wildcard_binds() {
    assert_eq!(local_base_url("127.0.0.1", 8080), "http://127.0.0.1:8080");
    assert_eq!(local_base_url("0.0.0.0", 1), "http://127.0.0.1:1");
    assert_eq!(local_base_url("::", 1), "http://[::1]:1");
    assert_eq!(local_base_url("::1", 1), "http://[::1]:1");
    assert_eq!(local_base_url("localhost,::1", 2), "http://localhost:2");
}
