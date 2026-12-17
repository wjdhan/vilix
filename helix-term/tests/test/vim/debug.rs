//! The debugger: what its commands say where there is nothing to debug,
//! and a session with an adapter that listens on a local port.
//!
//! The debugger is an Inherited feature: there is no Golden to compare it
//! with, so these tests are hand-written.

use super::misc::Session;
use super::*;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

fn status(app: &Application) -> String {
    app.editor
        .get_status()
        .map(|(status, _)| status.to_string())
        .unwrap_or_default()
}

/// With no debugging session every command that needs one says so, from its
/// key of the Leader menu and from its Ex name. Nothing is silent, and
/// ending a session that does not exist does not claim to end one.
#[tokio::test(flavor = "multi_thread")]
async fn debug_commands_say_that_no_debugger_is_running() -> anyhow::Result<()> {
    let mut session = Session::new("#[o|]#ne\ntwo\n").await?;
    for keys in [
        "\\Gc",
        "\\Gh",
        "\\Gi",
        "\\Go",
        "\\Gn",
        "\\Gv",
        "\\Gt",
        "\\Gr",
        "\\Gst",
        "\\Gsf",
        "\\Ge",
        "\\GE",
        ":debug-continue<ret>",
        ":debug-eval one<ret>",
    ] {
        // the message of the command before is gone first
        session.keys(&format!(":echo ''<ret>{keys}")).await?;
        assert!(
            status(&session.app).ends_with("Debugger is not running"),
            "{keys}: {:?}",
            status(&session.app)
        );
        assert!(session.app.editor.is_err(), "{keys}");
    }
    session.end().await
}

/// A breakpoint is kept with no debugger running. Its condition and its log
/// message are asked for where there is a breakpoint; on another line the
/// command says that there is none.
#[tokio::test(flavor = "multi_thread")]
async fn a_condition_needs_a_breakpoint_on_the_line() -> anyhow::Result<()> {
    let file = helpers::temp_file_with_contents("one\ntwo\n")?;
    let app = AppBuilder::new().with_file(file.path(), None).build()?;
    let mut session = Session::of(app).await?;
    for keys in ["\\GC", "\\GL"] {
        session.keys(keys).await?;
        assert_eq!(status(&session.app), "No breakpoint on the current line");
        session.keys(":echo ''<ret>").await?;
    }
    session.keys("\\Gb").await?;
    assert!(!session.app.editor.is_err(), "{}", status(&session.app));
    assert_eq!(session.app.editor.breakpoints[file.path()].len(), 1);
    session.keys("\\GC").await?;
    assert!(session.app.screen().join("\n").contains("condition:"));
    session.keys("x == 1<ret>").await?;
    let breakpoint = &session.app.editor.breakpoints[file.path()][0];
    assert_eq!(breakpoint.condition.as_deref(), Some("x == 1"));
    session.end().await
}

// ----- a session ---------------------------------------------------------------

/// The stand-in debug adapter: it listens on a local port, serves the one
/// editor that connects and debugs nothing.
struct Adapter {
    address: std::net::SocketAddr,
    /// The requests it got, in order: command and arguments.
    asked: Arc<Mutex<Vec<(String, Value)>>>,
    events: UnboundedSender<Value>,
}

impl Adapter {
    /// Starts an adapter that answers a request with what `answer` gives
    /// for its command and arguments: the body of the response, or the
    /// message of a failure, and the events that follow the response.
    async fn listen(
        mut answer: impl FnMut(&str, &Value) -> (Result<Value, &'static str>, Vec<Value>)
            + Send
            + 'static,
    ) -> anyhow::Result<Adapter> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (events, mut pushed) = unbounded_channel::<Value>();
        let (requests, mut received) = unbounded_channel::<Value>();
        let record = asked.clone();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let (reader, mut writer) = stream.into_split();
            tokio::spawn(async move {
                let mut reader = BufReader::new(reader);
                loop {
                    let mut size = 0;
                    loop {
                        let mut header = String::new();
                        if reader.read_line(&mut header).await.unwrap_or(0) == 0 {
                            return;
                        }
                        match header.trim().split_once(": ") {
                            Some(("Content-Length", length)) => size = length.parse().unwrap(),
                            Some(_) => {}
                            None => break,
                        }
                    }
                    let mut body = vec![0; size];
                    if reader.read_exact(&mut body).await.is_err() {
                        return;
                    }
                    if requests
                        .send(serde_json::from_slice(&body).unwrap())
                        .is_err()
                    {
                        return;
                    }
                }
            });
            let mut seq = 0;
            loop {
                let mut messages = Vec::new();
                tokio::select! {
                    Some(event) = pushed.recv() => messages.push(event),
                    request = received.recv() => {
                        let Some(request) = request else { return };
                        let command = request["command"].as_str().unwrap().to_owned();
                        let arguments = request["arguments"].clone();
                        let (body, events) = answer(&command, &arguments);
                        record.lock().unwrap().push((command.clone(), arguments));
                        let mut response = json!({
                            "type": "response", "request_seq": request["seq"],
                            "command": command, "success": body.is_ok(),
                        });
                        match body {
                            Ok(Value::Null) => {}
                            Ok(body) => response["body"] = body,
                            Err(message) => response["message"] = message.into(),
                        }
                        messages.push(response);
                        messages.extend(events);
                    }
                }
                for mut message in messages {
                    seq += 1;
                    message["seq"] = seq.into();
                    let text = message.to_string();
                    let framed = format!("Content-Length: {}\r\n\r\n{text}", text.len());
                    if writer.write_all(framed.as_bytes()).await.is_err() {
                        return;
                    }
                }
            }
        });
        Ok(Adapter {
            address,
            asked,
            events,
        })
    }

    /// The arguments of the requests of `command` it got.
    fn asked(&self, command: &str) -> Vec<Value> {
        let asked = self.asked.lock().unwrap();
        let of_command = asked.iter().filter(|(name, _)| name == command);
        of_command.map(|(_, arguments)| arguments.clone()).collect()
    }
}

fn event(name: &str, body: Value) -> Value {
    json!({"type": "event", "event": name, "body": body})
}

fn stopped(reason: &str) -> Value {
    event("stopped", json!({"reason": reason, "threadId": 1}))
}

/// The line the cursor is on, from 1.
fn line(app: &Application) -> usize {
    let (view, doc) = helix_view::current_ref!(app.editor);
    let text = doc.text().slice(..);
    text.char_to_line(doc.selection(view.id).primary().cursor(text)) + 1
}

/// A program is attached to at a local port, stops at a breakpoint set
/// before, shows its variables and the value of an expression, steps to
/// the next line and ends. What the adapter refuses is said in its words.
#[tokio::test(flavor = "multi_thread")]
async fn a_program_stops_is_inspected_steps_and_ends() -> anyhow::Result<()> {
    let file = tempfile::Builder::new().suffix(".debugged").tempfile()?;
    std::fs::write(file.path(), "one\ntwo\nthree\nfour\n")?;
    let path = file.path().to_owned();
    // the line the program is stopped at
    let at = Arc::new(Mutex::new(2));
    let stopped_at = at.clone();
    let adapter = Adapter::listen(move |command, arguments| {
        let quiet = |body| (Ok(body), Vec::new());
        match command {
            "initialize" => quiet(json!({
                "supportsConfigurationDoneRequest": true, "supportsTerminateRequest": true,
            })),
            "launch" => (Ok(Value::Null), vec![event("initialized", Value::Null)]),
            "setBreakpoints" => quiet(json!({"breakpoints": [{"verified": true, "line": 2}]})),
            "configurationDone" => (Ok(Value::Null), vec![stopped("breakpoint")]),
            "stackTrace" => quiet(json!({"stackFrames": [{
                "id": 31, "name": "main", "line": *stopped_at.lock().unwrap(), "column": 1,
                "source": {"path": path},
            }]})),
            "scopes" => quiet(json!({"scopes": [
                {"name": "Locals", "variablesReference": 7, "expensive": false},
            ]})),
            "variables" => quiet(json!({"variables": [
                {"name": "total", "value": "42", "variablesReference": 0},
            ]})),
            "evaluate" if arguments["expression"] == "total*2" => {
                quiet(json!({"result": "EIGHTY-FOUR", "variablesReference": 0}))
            }
            "evaluate" => (Err("no such name in this frame"), Vec::new()),
            "terminate" => (Ok(Value::Null), vec![event("terminated", Value::Null)]),
            _ => quiet(Value::Null),
        }
    })
    .await?;
    let loader = helpers::test_syntax_loader(Some(
        r#"
        [[language]]
        name = "debugged"
        scope = "source.debugged"
        file-types = ["debugged"]
        roots = []
        [language.debugger]
        name = "stand-in"
        transport = "stdio"
        command = "no-such-adapter"
        [[language.debugger.templates]]
        name = "run"
        request = "launch"
        args = { program = "prog" }
        "#
        .to_owned(),
    ));
    let app = AppBuilder::new()
        .with_lang_loader(loader)
        .with_file(file.path(), None)
        .build()?;
    let mut session = Session::of(app).await?;

    session.keys("j\\Gbgg").await?;
    let address = adapter.address;
    session
        .keys(&format!(":debug-remote {address} run<ret>"))
        .await?;
    assert!(session.wait_for(|app| line(app) == 2).await);
    assert_eq!(
        status(&session.app),
        "Thread 1 stopped because of breakpoint"
    );
    assert_eq!(adapter.asked("launch")[0]["program"], "prog");
    let sent = &adapter.asked("setBreakpoints")[0];
    assert_eq!(sent["source"]["path"], json!(file.path()));
    assert_eq!(sent["breakpoints"], json!([{"line": 2}]));

    session.keys("\\Gv").await?;
    let screen = session.app.screen().join("\n");
    assert!(screen.contains("Locals"), "{screen}");
    assert!(screen.contains("total = 42"), "{screen}");
    session.keys("<esc>").await?;
    assert_eq!(adapter.asked("scopes"), [json!({"frameId": 31})]);

    session.keys(":debug-eval total*2<ret>").await?;
    assert_eq!(status(&session.app), "EIGHTY-FOUR");
    session.keys(":debug-eval nothing<ret>").await?;
    assert!(
        status(&session.app).ends_with("no such name in this frame"),
        "{:?}",
        status(&session.app)
    );
    assert!(session.app.editor.is_err());
    // this adapter has no exception breakpoints to enable
    session.keys("\\Ge").await?;
    assert_eq!(
        status(&session.app),
        "Debugger offers no exception breakpoints"
    );
    assert!(adapter.asked("setExceptionBreakpoints").is_empty());

    // the program runs until the adapter says that it stopped again
    session.keys("\\Gn").await?;
    let running = |app: &Application| {
        let debugger = app.editor.debug_adapters.get_active_client();
        debugger.is_some_and(|debugger| debugger.thread_id.is_none())
    };
    assert!(session.wait_for(running).await);
    assert_eq!(adapter.asked("next"), [json!({"threadId": 1})]);
    *at.lock().unwrap() = 3;
    adapter.events.send(stopped("step"))?;
    assert!(session.wait_for(|app| line(app) == 3).await);
    assert_eq!(status(&session.app), "Thread 1 stopped because of step");

    session.keys("\\Gt").await?;
    let ended = |app: &Application| status(app).starts_with("Terminated debugging session");
    assert!(session.wait_for(ended).await);
    assert_eq!(adapter.asked("terminate"), [json!({"restart": false})]);
    assert_eq!(adapter.asked("disconnect").len(), 1);
    session.keys("\\Gc").await?;
    assert_eq!(status(&session.app), "Debugger is not running");
    session.end().await
}
