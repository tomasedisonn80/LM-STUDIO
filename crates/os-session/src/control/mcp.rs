// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! `lemonstudio --mcp`: lets an AI app of the user's own work on the open project. The AI app starts this program and
//! speaks the Model Context Protocol with it over its input and output (public specification,
//! modelcontextprotocol.io: one JSON-RPC message per line); each tool call goes on to the open Lemon Studio through
//! the control socket. Where that listens is in a file only the user can read, written when the user presses Connect
//! your AI in the Assistant's window (`write_connection`).
//!
//! The AI can read the project and propose changes. The user applies or discards every one of them in the window.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// The newest version of the protocol this was written for; an older one a client asks for is answered with itself.
const VERSION: &str = "2025-06-18";

/// Where the open Lemon Studio listens: an address and its token, one on each line.
pub fn connection_file() -> Option<PathBuf> {
    os_paths::user_file("ai-connection.txt")
}

/// Writes where the app listens to `file`, for this user's eyes only.
pub fn write_connection(file: &Path, at: &str, token: &str) -> std::io::Result<()> {
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d)?;
    }
    // Made anew, so that it has these rights from the start.
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(file)?.write_all(format!("{at}\n{token}\n").as_bytes())
}

/// Asks the app whose connection is in `file` for `method`.
pub fn ask(file: &Path, client: &str, method: &str, params: Value) -> Result<Value, String> {
    const CLOSED: &str = "Lemon Studio is not connected. In Lemon Studio, choose Tools > Assistant and press Connect your AI.";
    let text = std::fs::read_to_string(file).map_err(|_| CLOSED.to_string())?;
    let mut lines = text.lines();
    let (Some(at), Some(token)) = (lines.next(), lines.next()) else { return Err(CLOSED.into()) };
    let mut out = std::net::TcpStream::connect(at).map_err(|_| CLOSED.to_string())?;
    let mut read = BufReader::new(out.try_clone().map_err(|e| e.to_string())?);
    let mut call = |id: u32, method: &str, params: Value| -> Result<Value, String> {
        writeln!(out, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).map_err(|e| e.to_string())?;
        let mut line = String::new();
        read.read_line(&mut line).map_err(|e| e.to_string())?;
        let mut v: Value = serde_json::from_str(&line).map_err(|_| "Lemon Studio closed the connection".to_string())?;
        match v.get("error") {
            Some(e) => Err(e.get("message").and_then(Value::as_str).unwrap_or("it did not work").to_string()),
            None => Ok(v["result"].take()),
        }
    };
    call(1, "hello", json!({ "name": client, "token": token }))?;
    call(2, method, params)
}

fn tools() -> Value {
    let none = json!({ "type": "object", "properties": {} });
    let read = |name: &str, text: &str, input: Value| json!({ "name": name, "description": text, "inputSchema": input, "annotations": { "readOnlyHint": true } });
    json!([
        read("read_project", "The open project: tempo, channels, mixer tracks, patterns and playlist, with the ids that commands take.", none.clone()),
        read("read_notes", "The notes of one pattern.", json!({ "type": "object", "properties": { "pattern": { "type": "integer", "description": "The pattern's id" } }, "required": ["pattern"] })),
        read("list_plugins", "The instruments and effects that can be added, by name.", none.clone()),
        read("read_parameters", "The controls of the plugin on a channel or mixer slot.", json!({ "type": "object", "properties": { "owner": { "type": "integer", "description": "The id of the channel or slot" } }, "required": ["owner"] })),
        read("describe_commands", "Every command that propose_changes takes, with its fields.", none),
        json!({
            "name": "propose_changes",
            "description": "Proposes changes to the open project. The user sees them in Lemon Studio and applies or discards them; nothing changes before that. Read the project first for the ids.",
            "inputSchema": { "type": "object", "properties": {
                "name": { "type": "string", "description": "What the changes do, in a few words" },
                "commands": { "type": "array", "items": { "type": "object" }, "description": "Commands in order, such as {\"op\": \"set_tempo\", \"bpm\": 128}" }
            }, "required": ["name", "commands"] }
        })
    ])
}

/// The answer to message `line` of an AI app; none for a notification. `app` asks the open Lemon Studio.
pub fn answer(line: &str, app: &mut dyn FnMut(&str, Value) -> Result<Value, String>) -> Option<String> {
    let fail = |id: Value, code: i32, message: &str| Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }).to_string());
    let Ok(v) = serde_json::from_str::<Value>(line) else { return fail(Value::Null, -32700, "not JSON") };
    let id = v.get("id")?.clone();
    let params = v.get("params").cloned().unwrap_or(Value::Null);
    let result = match v.get("method").and_then(Value::as_str).unwrap_or_default() {
        "initialize" => {
            let wanted = params.get("protocolVersion").and_then(Value::as_str).filter(|w| *w < VERSION).unwrap_or(VERSION);
            json!({ "protocolVersion": wanted, "capabilities": { "tools": {} }, "serverInfo": { "name": "Lemon Studio", "version": crate::version::VERSION },
                "instructions": "Lemon Studio is a music program. Read the project, then propose changes; the user approves each one in the program." })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => {
            let method = match params.get("name").and_then(Value::as_str).unwrap_or_default() {
                "read_project" => "state",
                "read_notes" => "notes",
                "list_plugins" => "plugins",
                "read_parameters" => "params",
                "describe_commands" => "describe",
                "propose_changes" => "propose",
                _ => return fail(id, -32602, "no such tool"),
            };
            let arguments = params.get("arguments").cloned().filter(Value::is_object).unwrap_or_else(|| json!({}));
            let (text, wrong) = match app(method, arguments) {
                Ok(v) if method == "propose" => (format!("Lemon Studio is asking the user to apply or discard this. It would change:\n{}", v["changes"]), false),
                Ok(v) => (v.to_string(), false),
                Err(e) => (e, true),
            };
            json!({ "content": [{ "type": "text", "text": text }], "isError": wrong })
        }
        _ => return fail(id, -32601, "no such method"),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string())
}

/// Answers the AI app that started this program until it closes the input.
pub fn serve() {
    let Some(file) = connection_file() else { return };
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(a) = answer(&line, &mut |method, params| ask(&file, "Your AI", method, params)) {
            if writeln!(out, "{a}").and_then(|_| out.flush()).is_err() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ai_app_reads_and_proposes_but_never_applies() {
        let mut asked = Vec::new();
        let mut call = |line: Value| {
            let a = answer(&line.to_string(), &mut |m, p| {
                asked.push((m.to_string(), p));
                if m == "notes" { Err("no pattern 9".into()) } else { Ok(json!({ "changes": ["tempo"] })) }
            });
            a.map(|a| serde_json::from_str::<Value>(&a).unwrap())
        };
        let hi = call(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2024-11-05" } })).unwrap();
        assert_eq!(hi["result"]["protocolVersion"], "2024-11-05");
        assert!(call(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
        let list = call(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).unwrap();
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 6);
        let tool = |name: &str, arguments: Value| json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": name, "arguments": arguments } });
        let p = call(tool("propose_changes", json!({ "name": "Faster", "commands": [{ "op": "set_tempo", "bpm": 140 }] }))).unwrap();
        assert_eq!(p["result"]["isError"], false);
        let n = call(tool("read_notes", json!({ "pattern": 9 }))).unwrap();
        assert_eq!((&n["result"]["isError"], &n["result"]["content"][0]["text"]), (&json!(true), &json!("no pattern 9")));
        assert!(call(tool("apply", json!({}))).unwrap().get("error").is_some());
        assert_eq!(asked.iter().map(|a| a.0.as_str()).collect::<Vec<_>>(), ["propose", "notes"]);
    }

    /// Through the socket, to a project that is served.
    #[cfg(feature = "rpc")]
    #[test]
    fn a_tool_call_reaches_the_open_project() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ai-connection.txt");
        assert!(ask(&file, "AI", "state", json!({})).unwrap_err().contains("Connect your AI"));
        let mut s = crate::session::Session::new(crate::projects::test_project(), crate::transport::Transport::new(None), crate::settings_file::SettingsStore::memory());
        let server = crate::control::server::start("0", crate::control::Level::Propose, || {}).unwrap();
        write_connection(&file, &server.at, server.token.as_deref().unwrap()).unwrap();
        s.rpc_server = Some(server);
        let answers = std::thread::spawn(move || {
            let state = ask(&file, "AI", "state", json!({}));
            let apply = ask(&file, "AI", "apply", json!({ "commands": [{ "op": "set_tempo", "bpm": 99 }] }));
            let propose = ask(&file, "AI", "propose", json!({ "name": "Slow", "commands": [{ "op": "set_tempo", "bpm": 99 }] }));
            (state, apply, propose)
        });
        while !answers.is_finished() {
            crate::control::server::serve_tick(&mut s);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let (state, apply, propose) = answers.join().unwrap();
        assert_eq!(state.unwrap()["channels"].as_array().unwrap().len(), 5);
        assert!(apply.is_err(), "an AI may only propose");
        assert!(propose.is_ok());
        assert_eq!(s.tempo(), 130.0);
        assert_eq!(s.control.proposals.len(), 1);
    }
}
