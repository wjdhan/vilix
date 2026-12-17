//! A deterministic stdio peer for application tests. No installed server, interpreter,
//! global environment override or production startup hook is needed.
use serde_json::{json, Value};
use std::io::{self, BufRead, Read, Write};

fn send(msg: Value) -> io::Result<()> {
    let mut out = io::stdout().lock();
    let body = msg.to_string();
    write!(out, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    out.flush()
}
fn range(line: usize, end: usize) -> Value {
    json!({"start":{"line":line,"character":0},"end":{"line":line,"character":end}})
}
fn main() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut workspace_uri = Value::Null;
    // the documents whose text begins with `rich`: they get diagnostics of
    // every severity and symbols within symbols
    let mut rich = std::collections::HashSet::new();
    // the documents whose text begins with `snip`: they are offered an
    // item that replaces a range, a snippet and a plain word, and their
    // ranges are formatted by the line they start on
    let mut snip = std::collections::HashSet::new();
    // `--highlight`: highlights of the document instead of references, so
    // that which of the two a request was is told by which peer answers
    let highlight = std::env::args().any(|arg| arg == "--highlight");
    // the highlights asked for on line 4 wait for the next change of the
    // document: their answer is of a text that is no more
    let mut withheld = None;
    loop {
        let mut size = 0;
        loop {
            let mut line = String::new();
            if input.read_line(&mut line)? == 0 {
                return Ok(());
            }
            if line.trim().is_empty() {
                break;
            }
            if let Some(n) = line.strip_prefix("Content-Length:") {
                size = n.trim().parse().unwrap()
            }
        }
        let mut buf = vec![0; size];
        input.read_exact(&mut buf)?;
        let msg: Value = serde_json::from_slice(&buf)?;
        let p = &msg["params"];
        let uri = &p["textDocument"]["uri"];
        let loc = |line| json!({"uri":uri,"range":range(line,1)});
        let edit = |text: &Value| json!({"changes":{(uri.as_str().unwrap()):[{"range":range(0,3),"newText":text}]}});
        let result = match msg["method"].as_str().unwrap_or("") {
            "initialize" if highlight => {
                json!({"capabilities": {"textDocumentSync":1, "documentHighlightProvider":true}})
            }
            "textDocument/documentHighlight" if p["position"]["line"] == 4 => {
                withheld = Some(msg["id"].clone());
                continue;
            }
            "textDocument/documentHighlight" if p["position"]["line"] == 2 => {
                json!([
                    {"range":{"start":{"line":1,"character":2},"end":{"line":1,"character":3}},"kind":2},
                    {"range":range(3,1),"kind":2},
                    {"range":range(2,3),"kind":3}
                ])
            }
            "textDocument/documentHighlight" => json!([]),
            "textDocument/didChange" => {
                if let Some(id) = withheld.take() {
                    send(json!({"jsonrpc":"2.0","id":id,"result":[{"range":range(4,4)}]}))?;
                }
                continue;
            }
            "initialize" => {
                json!({"capabilities": {
                    "textDocumentSync":1, "definitionProvider":true,
                    "typeDefinitionProvider":true, "hoverProvider":true,
                    "renameProvider":true, "codeActionProvider":true,
                    "signatureHelpProvider":{}, "documentRangeFormattingProvider":true,
                    "referencesProvider":true, "implementationProvider":true,
                    "declarationProvider":true,
                    "documentSymbolProvider":true, "workspaceSymbolProvider":true,
                    "completionProvider":{}
                }})
            }
            "workspace/symbol" if p["query"] == "outside" => {
                json!([{"name":"outside","kind":12,"location":{"uri":workspace_uri,"range":range(5,1)}}])
            }
            "textDocument/didOpen" => {
                workspace_uri = uri.clone();
                let text = p["textDocument"]["text"].as_str().unwrap_or("");
                if text.starts_with("snip") {
                    snip.insert(uri.as_str().unwrap_or("").to_string());
                }
                let diagnostics: Vec<Value> = if text.starts_with("rich") {
                    rich.insert(uri.as_str().unwrap_or("").to_string());
                    // in no order; one over two lines, one of no character,
                    // one with no severity, one that says two lines
                    vec![
                        json!({"range":range(5,2),"message":"error 5","severity":1}),
                        json!({"range":{"start":{"line":3,"character":1},"end":{"line":4,"character":2}},"message":"warning 3","severity":2}),
                        json!({"range":{"start":{"line":1,"character":2},"end":{"line":1,"character":5}},"message":"hint 1\nmore","severity":4}),
                        json!({"range":range(1,1),"message":"info 1","severity":3}),
                        json!({"range":{"start":{"line":2,"character":1},"end":{"line":2,"character":1}},"message":"plain 2"}),
                    ]
                } else {
                    [1,3,5].map(|n| json!({"range":range(n,2),"message":format!("diagnostic {n}"),"severity":1})).into()
                };
                send(
                    json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":uri,"diagnostics":diagnostics}}),
                )?;
                continue;
            }
            "textDocument/definition"
                if p["position"]["line"] == 0 && p["position"]["character"] == 4 =>
            {
                loc(5)
            }
            "textDocument/definition" if p["position"]["line"] == 2 => {
                json!([loc(3), loc(4), loc(5)])
            }
            "textDocument/definition" => loc(2),
            "textDocument/typeDefinition" => loc(4),
            "textDocument/declaration" => loc(4),
            // by the line of the cursor: places in two files in no order,
            // one place, none
            "textDocument/references" | "textDocument/implementation"
                if p["position"]["line"] == 2 =>
            {
                let more = format!("{}.more", uri.as_str().unwrap());
                json!([
                    {"uri":more,"range":range(1,3)},
                    loc(3),
                    {"uri":uri,"range":{"start":{"line":1,"character":2},"end":{"line":1,"character":5}}},
                    {"uri":more,"range":range(0,1)},
                    loc(1)
                ])
            }
            "textDocument/references" | "textDocument/implementation"
                if p["position"]["line"] == 4 =>
            {
                json!([loc(5)])
            }
            "textDocument/references" | "textDocument/implementation"
                if p["position"]["line"] == 5 =>
            {
                json!([])
            }
            "textDocument/references" | "textDocument/implementation" => json!([loc(1), loc(3)]),
            "textDocument/documentSymbol" if rich.contains(uri.as_str().unwrap_or("")) => {
                let name = |line: usize, start: usize| json!({"start":{"line":line,"character":start},"end":{"line":line,"character":start + 3}});
                json!([
                    {"name":"outer","kind":5,"range":range(0,8),"selectionRange":name(0,5),"children":[
                        {"name":"inner","kind":6,"range":range(1,5),"selectionRange":name(1,2)}
                    ]},
                    {"name":"tag","kind":12,"range":range(2,3),"selectionRange":range(2,3)}
                ])
            }
            "textDocument/documentSymbol"
                if p["textDocument"]["uri"]
                    .as_str()
                    .unwrap_or("")
                    .ends_with(".none.scripted") =>
            {
                json!([])
            }
            "textDocument/documentSymbol" => {
                json!([{"name":"tag","kind":12,"range":range(2,3),"selectionRange":range(2,3)}])
            }
            "textDocument/hover" => {
                json!({"contents":format!("Scripted hover at {}:{}",p["position"]["line"],p["position"]["character"])})
            }
            "textDocument/rename" => edit(&p["newName"]),
            "textDocument/codeAction" => {
                json!([{"title":"Fix selection","kind":"quickfix","edit":{"changes":{(uri.as_str().unwrap()):[{"range":p["range"],"newText":"fixed"}]}}}])
            }
            // the first replaces the line up to the cursor and adds a line
            // above the document, the second has two placeholders
            "textDocument/completion" if snip.contains(uri.as_str().unwrap_or("")) => {
                let line = p["position"]["line"].as_u64().unwrap() as usize;
                let typed = p["position"]["character"].as_u64().unwrap() as usize;
                json!([
                    {"label":"zeta_edit","documentation":"DOC-EDIT replaces the line",
                     "textEdit":{"range":range(line,typed),"newText":"REPLACED.zeta"},
                     "additionalTextEdits":[{"range":range(0,0),"newText":"ADDED\n"}]},
                    {"label":"zeta_snip","documentation":"DOC-SNIP has placeholders",
                     "insertTextFormat":2,"insertText":"call(${1:first}, ${2:second})$0"},
                    {"label":"zeta_plain"}
                ])
            }
            // in no order, one with a text to sort by, one whose text is not its label
            "textDocument/completion" => json!([
                {"label":"tagged"}, {"label":"tag"}, {"label":"table","sortText":"a"},
                {"label":"other"}, {"label":"tap","insertText":"tapir"}
            ]),
            "textDocument/signatureHelp" => json!({"signatures":[{"label":"tag(value)"}]}),
            // by the line the range starts on: no answer, an error, an edit
            // of text outside the range, nothing to change
            "textDocument/rangeFormatting" if snip.contains(uri.as_str().unwrap_or("")) => {
                let asked = &p["range"];
                match asked["start"]["line"].as_u64().unwrap() {
                    5 => continue,
                    4 => {
                        send(
                            json!({"jsonrpc":"2.0","id":msg["id"],"error":{"code":-32603,"message":"scripted refusal"}}),
                        )?;
                        continue;
                    }
                    3 => json!([{"range":range(0,1),"newText":"OUTSIDE"}]),
                    2 => Value::Null,
                    _ => {
                        let start = asked["start"]["character"].as_u64().unwrap();
                        let end = asked["end"]["character"].as_u64().unwrap();
                        json!([{"range":asked,"newText":format!("<{start}-{end}>")}])
                    }
                }
            }
            "textDocument/rangeFormatting" => json!([{"range":p["range"],"newText":"formatted\n"}]),
            "exit" => return Ok(()),
            _ if msg.get("id").is_none() => continue,
            _ => Value::Null,
        };
        send(json!({"jsonrpc":"2.0","id":msg["id"],"result":result}))?;
    }
}
