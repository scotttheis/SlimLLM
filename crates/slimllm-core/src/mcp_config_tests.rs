use super::*;
use crate::config::Config;

#[test]
fn entries_parse_with_defaults_and_validate() {
    let config = Config::from_toml(
        r#"
config_version = 1
[[mcp]]
name = "files"
command = "my-server"
args = ["--root", "C:\\data"]
env = { TOKEN = "${MY_TOKEN}" }
auto_approve = ["read"]

[[mcp]]
name = "web"
transport = "http"
url = "http://127.0.0.1:9000/mcp"
headers = { Authorization = "Bearer ${WEB_KEY}" }
enabled = false
tools_allow = ["search", "fetch"]
tools_deny = ["fetch"]
timeout_secs = 5
"#,
    )
    .unwrap();
    let [files, web] = config.mcp.as_slice() else {
        panic!("two entries expected")
    };
    assert_eq!(files.transport, McpTransport::Stdio);
    assert!(files.enabled && files.timeout_secs == 60);
    assert!(files.auto_approved("read") && !files.auto_approved("write"));
    assert!(files.tool_enabled("anything"));
    assert!(!web.enabled);
    assert!(web.tool_enabled("search") && !web.tool_enabled("fetch") && !web.tool_enabled("x"));
}

#[test]
fn bad_entries_are_clear_errors() {
    let check = |entry: &str| {
        Config::from_toml(&format!("config_version = 1\n[[mcp]]\n{entry}"))
            .unwrap_err()
            .to_string()
    };
    assert!(check("name = \"a__b\"\ncommand = \"x\"").contains("no '__'"));
    assert!(check("name = \"a\"").contains("needs `command`"));
    assert!(check("name = \"a\"\ntransport = \"http\"").contains("needs `url`"));
    assert!(check("name = \"a\"\ntransport = \"http\"\nurl = \"https://x\"").contains("https"));
    assert!(check("name = \"a\"\ncommand = \"x\"\nbogus = 1").contains("bogus"));
    let twice = "config_version = 1\n[[mcp]]\nname = \"a\"\ncommand = \"x\"\n\
                 [[mcp]]\nname = \"a\"\ncommand = \"y\"";
    let error = Config::from_toml(twice).unwrap_err().to_string();
    assert!(error.contains("used twice"), "{error}");
}

#[test]
fn named_remote_grants_parse_and_validate() {
    let config = Config::from_toml(
        r#"
config_version = 1
[mcp_server.grants]
game-pc = ["chat", "files__read_file"]
"#,
    )
    .unwrap();
    assert_eq!(
        config.mcp_server.grants["game-pc"],
        ["chat", "files__read_file"]
    );

    for grants in [
        "[mcp_server.grants]\n\"bad name\" = [\"chat\"]",
        "[mcp_server.grants]\ngame = [\"\"]",
        "[mcp_server.grants]\ngame = [\"chat\", \"chat\"]",
    ] {
        let error = Config::from_toml(&format!("config_version = 1\n{grants}"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("mcp_server.grants"), "{error}");
    }
}

#[test]
fn remote_game_chat_limits_have_defaults_and_reject_unsafe_values() {
    let config = Config::from_toml("config_version = 1").unwrap();
    assert_eq!(config.mcp_server.request_secs, 300);
    assert_eq!(config.mcp_server.max_chats, 2);

    for settings in [
        "request_secs = 0",
        "request_secs = 301",
        "max_chats = 0",
        "max_chats = 3",
    ] {
        let error = Config::from_toml(&format!("config_version = 1\n[mcp_server]\n{settings}"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("[mcp_server]"), "{error}");
    }
}

#[test]
fn env_references_expand() {
    let missing = "SLIMLLM_TEST_MCP_EXPAND_UNSET_42";
    let error = expand_env(&format!("x ${{{missing}}}")).unwrap_err();
    assert!(error.to_string().contains(missing));
    // `set_var` is unsafe in edition 2024; PATH is always set, so test with it.
    let path = std::env::var("PATH").unwrap();
    assert_eq!(expand_env("a ${PATH} b").unwrap(), format!("a {path} b"));
    assert_eq!(expand_env("plain").unwrap(), "plain");
    assert!(expand_env("${OPEN").is_err());
}

#[test]
fn the_example_config_mcp_block_parses_when_uncommented() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/slimllm.example.toml");
    let text = std::fs::read_to_string(path).unwrap();
    let start = text.find("# --- MCP examples start").unwrap();
    let end = text.find("# --- MCP examples end").unwrap();
    let block: String = text[start..end]
        .lines()
        .skip(1)
        .filter_map(|line| line.strip_prefix("# "))
        .filter(|line| {
            !line.starts_with("# ")
                && !line.starts_with('`')
                && !line.starts_with("MCP ")
                && !line.starts_with("A server")
        })
        .map(|line| format!("{line}\n"))
        .collect();
    let config = Config::from_toml(&format!("config_version = 1\n{block}"))
        .unwrap_or_else(|e| panic!("{e}\n{block}"));
    assert!(config.mcp_server.enabled_tools.is_some());
    assert_eq!(config.mcp.len(), 2);
    assert_eq!(config.mcp[0].env["API_TOKEN"], "${MY_TOKEN}");
    assert_eq!(config.mcp[1].transport, McpTransport::Http);
}

#[test]
fn protocol_is_auto_legacy_or_modern() {
    let toml = |line: &str| {
        format!("config_version = 1\n[[mcp]]\nname = \"a\"\ncommand = \"x\"\n{line}\n")
    };
    let protocol = |line: &str| Config::from_toml(&toml(line)).unwrap().mcp[0].protocol;
    assert_eq!(protocol(""), McpProtocol::Auto);
    assert_eq!(protocol("protocol = \"legacy\""), McpProtocol::Legacy);
    assert_eq!(protocol("protocol = \"modern\""), McpProtocol::Modern);
    let error = Config::from_toml(&toml("protocol = \"new\"")).unwrap_err();
    let error = error.to_string();
    for name in ["auto", "legacy", "modern"] {
        assert!(error.contains(name), "{error}");
    }
}
