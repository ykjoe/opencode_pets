use opencode_monitor::auth::{load_password, service_config_path};
use opencode_monitor::{MonitorClient, discover_server};
use std::path::Path;

#[test]
fn integration_poll_state_against_local_server() {
    // 仅在本地有 OpenCode server 运行时执行
    let server_url = match discover_server() {
        Ok(url) => url,
        Err(e) => {
            eprintln!("Skipping integration test: OpenCode server not discoverable: {e}");
            return;
        }
    };

    let config_path_str = service_config_path();
    let config_path = Path::new(&config_path_str);
    let password = match load_password(config_path) {
        Ok(pw) => pw,
        Err(e) => {
            eprintln!("Skipping integration test: cannot load password: {e}");
            return;
        }
    };

    let client = MonitorClient::new(server_url.clone(), password).expect("client builds");
    let state = client.poll_state().expect("poll state succeeds");

    assert!(state.connected, "should be connected");
    assert!(!state.server_url.is_empty(), "server url should be set");
    assert!(
        state.server_version.is_some(),
        "server version should be set"
    );
    eprintln!(
        "Integration test: connected={}, server={}, version={:?}, active={}, total={}, conversations={}",
        state.connected,
        state.server_url,
        state.server_version,
        state.active_conversations,
        state.total_conversations,
        state.conversations.len()
    );
    for c in &state.conversations {
        eprintln!(
            "  conversation: id={} title={:?} status={} tokens={:?}",
            c.id, c.title, c.status, c.token_count
        );
    }
}
