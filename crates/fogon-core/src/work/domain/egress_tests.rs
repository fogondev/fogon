use super::egress::{EgressInputs, egress_allowlist, git_host, registry_hosts};
use super::{HostPattern, McpServer, McpTransport};

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn http(name: &str, url: &str) -> McpServer {
    McpServer {
        name: name.to_owned(),
        transport: McpTransport::Http {
            url: url.to_owned(),
        },
        secrets: Vec::new(),
        tools: Vec::new(),
    }
}

#[test]
fn the_git_host_comes_from_https_ssh_and_scp_like_urls() {
    assert_eq!(
        git_host("https://github.com/o/r.git").as_deref(),
        Some("github.com")
    );
    assert_eq!(
        git_host("https://user@GitLab.example.com:8443/o/r").as_deref(),
        Some("gitlab.example.com")
    );
    assert_eq!(
        git_host("ssh://git@bitbucket.org:22/o/r.git").as_deref(),
        Some("bitbucket.org")
    );
    assert_eq!(
        git_host("git@github.com:o/r.git").as_deref(),
        Some("github.com")
    );
    assert_eq!(git_host("/srv/git/r.git"), None);
    assert_eq!(git_host("file:///srv/git/r.git"), None);
    assert_eq!(
        git_host("https://localhost/r"),
        None,
        "a name with no dot is not a git host"
    );
}

#[test]
fn the_registries_follow_the_lockfiles_of_the_stack() {
    let hosts = registry_hosts(&strings(&[
        "pnpm-lock.yaml",
        "Cargo.lock",
        "go.sum",
        "uv.lock",
        "README.md",
    ]));
    let hosts: Vec<&str> = hosts.iter().map(String::as_str).collect();
    assert_eq!(
        hosts,
        [
            "crates.io",
            "files.pythonhosted.org",
            "index.crates.io",
            "proxy.golang.org",
            "pypi.org",
            "registry.npmjs.org",
            "static.crates.io",
            "sum.golang.org",
        ]
    );
    assert!(registry_hosts(&strings(&["README.md", "Makefile"])).is_empty());
}

#[test]
fn nothing_computed_nothing_allowed() {
    assert_eq!(
        egress_allowlist(&EgressInputs::default()),
        Vec::<String>::new()
    );
}

#[test]
fn the_allowlist_is_the_provider_the_git_hosts_the_stack_the_http_servers_and_the_additions() {
    let provider = strings(&["api.anthropic.com"]);
    let repos = strings(&[
        "https://github.com/acme/shop.git",
        "git@gitlab.example.com:acme/infra.git",
    ]);
    let files = strings(&["Cargo.toml", "package.json"]);
    let servers = [
        http("search", "https://mcp.example.org:8443/v1"),
        http("local", "http://localhost:9000/x"),
        McpServer {
            name: "files".to_owned(),
            transport: McpTransport::Stdio {
                command: "npx".to_owned(),
                args: Vec::new(),
                install: None,
            },
            secrets: Vec::new(),
            tools: Vec::new(),
        },
    ];
    let additions = [
        HostPattern::new("*.npmjs.org").expect("pattern"),
        HostPattern::new("api.anthropic.com").expect("pattern"),
    ];
    let list = egress_allowlist(&EgressInputs {
        provider_hosts: &provider,
        repo_urls: &repos,
        stack_files: &files,
        mcp_servers: &servers,
        additions: &additions,
    });
    assert_eq!(
        list,
        [
            "*.npmjs.org",
            "api.anthropic.com",
            "api.github.com",
            "crates.io",
            "github.com",
            "gitlab.example.com",
            "index.crates.io",
            "mcp.example.org",
            "registry.npmjs.org",
            "static.crates.io",
        ],
        "sorted, deduplicated, a local http server and a stdio one add nothing"
    );
}

#[test]
fn the_same_inputs_in_another_order_give_the_same_list() {
    let a = strings(&["https://github.com/a/b", "https://gitlab.com/a/b"]);
    let b = strings(&["https://gitlab.com/a/b", "https://github.com/a/b"]);
    let list = |repos: &[String]| {
        egress_allowlist(&EgressInputs {
            repo_urls: repos,
            ..EgressInputs::default()
        })
    };
    assert_eq!(list(&a), list(&b));
}

#[test]
fn a_derived_host_that_is_not_a_plain_name_never_reaches_the_list() {
    let repos = strings(&[
        "https://-oops.example.com/r",
        "https://bad_host.example.com/r",
        "https://ok.example.com/r",
    ]);
    let provider = strings(&["--flag", "API.Example.COM"]);
    let list = egress_allowlist(&EgressInputs {
        provider_hosts: &provider,
        repo_urls: &repos,
        ..EgressInputs::default()
    });
    assert_eq!(list, ["api.example.com", "ok.example.com"]);
}
