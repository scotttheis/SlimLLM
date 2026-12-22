//! The Internet button: a real click switches it, and with it on the model reads a web page
//! without an approval dialog, even with no MCP servers configured.

use eframe::egui;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::backend::tests::{ask, setup, until};
use crate::state::Role;
use crate::view::tests::{frame, pointer, sized, state};
use crate::view_tools::internet_button_id;

#[test]
fn clicking_the_button_switches_the_internet() {
    let ctx = egui::Context::default();
    let mut state = state();
    // The side panels slide open over several frames; the button sits in the right one.
    for _ in 0..120 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    let click = |state: &mut crate::state::GuiState| {
        let at = ctx
            .read_response(internet_button_id())
            .expect("Internet button drawn")
            .rect
            .center();
        frame(&ctx, state, pointer(at, None));
        frame(&ctx, state, pointer(at, Some(true)));
        frame(&ctx, state, pointer(at, Some(false)));
        frame(&ctx, state, pointer(at, None));
    };
    assert!(!state.internet, "off by default");
    click(&mut state);
    assert!(state.internet);
    click(&mut state);
    assert!(!state.internet);
}

/// One HTTP page on a free port, without a web framework.
async fn page(body: &'static str) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/page", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = [0u8; 4096];
            let _ = socket.read(&mut buf).await;
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(reply.as_bytes()).await;
        }
    });
    url
}

#[tokio::test(flavor = "multi_thread")]
async fn with_the_internet_on_a_page_is_read_without_asking() {
    let url = page("<html><body><p>The secret word is plum.</p></body></html>").await;
    let (mut state, mut backend, _) = setup(Some("mock-model")).await;
    state.internet = true;
    ask(
        &mut state,
        &mut backend,
        &format!(r#"CALL internet__fetch {{"url":"{url}"}}"#),
    );
    until(&mut state, &mut backend, |s| {
        s.streaming.is_none() || s.tools.approval.is_some()
    })
    .await;
    assert!(
        state.tools.approval.is_none(),
        "an approval dialog appeared"
    );
    let tool = state
        .lines
        .iter()
        .find_map(|l| l.tool.as_ref())
        .expect("a tool block");
    assert_eq!(tool.name, "internet__fetch");
    assert!(!tool.is_error, "{:?}", tool.result);
    assert!(tool.result.as_deref().unwrap_or("").contains("plum"));
    let last = state.lines.last().unwrap();
    assert_eq!(last.role, Role::Assistant);
    assert!(last.text.contains("plum"), "{}", last.text);
}
