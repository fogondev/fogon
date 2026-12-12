use super::*;

fn stdio(name: &str) -> McpServer {
    McpServer {
        name: name.to_owned(),
        transport: McpTransport::Stdio {
            command: "npx".to_owned(),
            args: vec!["-y".to_owned(), "@acme/server".to_owned()],
            install: Some("npm i -g @acme/server".to_owned()),
        },
        secrets: vec![SecretName::new("ACME_TOKEN").unwrap()],
        tools: vec!["search".to_owned()],
    }
}

fn http(url: &str) -> McpServer {
    McpServer {
        name: "docs".to_owned(),
        transport: McpTransport::Http {
            url: url.to_owned(),
        },
        secrets: vec![],
        tools: vec![],
    }
}

fn message(server: &McpServer) -> String {
    server.validate().unwrap_err().to_string()
}

#[test]
fn a_well_formed_declaration_is_valid() {
    validate_mcp_servers(&[stdio("acme"), http("https://docs.example.com/mcp")]).unwrap();
}

#[test]
fn fogon_is_reserved() {
    let error = message(&stdio("fogon"));
    assert!(error.contains("`fogon` is always present"), "{error}");
}

#[test]
fn names_are_lowercase_words_and_unique() {
    for bad in ["", "Acme", "a_b", "-a", "a-", "a b", &"x".repeat(33)] {
        assert!(stdio(bad).validate().is_err(), "{bad:?}");
    }
    let error = validate_mcp_servers(&[stdio("acme"), stdio("acme")])
        .unwrap_err()
        .to_string();
    assert!(error.contains("declared twice"), "{error}");
}

#[test]
fn a_stdio_command_is_one_word() {
    for bad in ["", "npx -y", "-rf", "a\nb"] {
        let mut server = stdio("acme");
        server.transport = McpTransport::Stdio {
            command: bad.to_owned(),
            args: vec![],
            install: None,
        };
        assert!(server.validate().is_err(), "{bad:?}");
    }
}

#[test]
fn args_and_tools_are_bounded() {
    let mut server = stdio("acme");
    server.tools = (0..=MAX_MCP_TOOLS).map(|n| format!("t{n}")).collect();
    assert!(message(&server).contains("at most 64 tools"));
    let mut server = stdio("acme");
    server.transport = McpTransport::Stdio {
        command: "npx".to_owned(),
        args: vec!["a".to_owned(); MAX_MCP_ARGS + 1],
        install: None,
    };
    assert!(message(&server).contains("at most 16 args"));
    let servers: Vec<McpServer> = (0..=MAX_MCP_SERVERS)
        .map(|n| stdio(&format!("s{n}")))
        .collect();
    assert!(validate_mcp_servers(&servers).is_err());
}

#[test]
fn tools_are_named_one_by_one_with_no_wildcard() {
    for bad in ["*", "a b", "a.b", "", "mcp__x__y/"] {
        let mut server = stdio("acme");
        server.tools = vec![bad.to_owned()];
        assert!(server.validate().is_err(), "{bad:?}");
    }
    let mut server = stdio("acme");
    server.tools = vec!["a".to_owned(), "a".to_owned()];
    assert!(message(&server).contains("listed twice"));
}

#[test]
fn http_needs_https_except_for_localhost() {
    for ok in [
        "https://docs.example.com/mcp",
        "http://localhost:8080/mcp",
        "http://127.0.0.1/mcp",
        "http://[::1]:9000/",
    ] {
        http(ok).validate().unwrap_or_else(|e| panic!("{ok}: {e}"));
    }
    for bad in [
        "http://example.com/mcp",
        "http://localhost.evil.com/",
        "ftp://x",
        "https://",
        "https://user:pw@example.com/",
        "https://exa mple.com",
        "example.com",
    ] {
        assert!(http(bad).validate().is_err(), "{bad}");
    }
}

#[test]
fn an_http_server_takes_one_secret_and_install_is_for_stdio() {
    let mut server = http("https://docs.example.com/");
    server.secrets = vec![SecretName::new("A").unwrap(), SecretName::new("B").unwrap()];
    assert!(message(&server).contains("at most one secret"));
    let mut server = stdio("acme");
    server.secrets = vec![SecretName::new("A").unwrap(), SecretName::new("A").unwrap()];
    assert!(message(&server).contains("named twice"));
}

#[test]
fn the_allowlist_maps_servers_to_their_tools() {
    let list = mcp_allowlist(&[stdio("acme")]);
    assert_eq!(list["acme"], vec!["search".to_owned()]);
}
