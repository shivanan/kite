//! Lets assistants such as Claude and ChatGPT talk to Kite, over the Model Context Protocol.
//!
//! An assistant starts `kite mcp`, which speaks the protocol on its input and output. It has no mail and no logins:
//! each use of a tool is passed to the Kite that is running, which decides whether to answer. See `assistants.rs`.
//!
//! Assistants differ in age. Up to 2025-11-25 they open with a handshake; since 2026-07-28 every request says its version instead.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

const MODERN: &str = "2026-07-28";
/// With a handshake, newest first.
const EARLIER: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const CLIENT: &str = "io.modelcontextprotocol/clientInfo";
const SERVER: &str = "io.modelcontextprotocol/serverInfo";

/// Longest request or answer between `kite mcp` and Kite, in bytes.
pub const LONGEST: u64 = 4_000_000;
/// Gmail may have to be asked, so this is generous.
const PATIENCE: Duration = Duration::from_secs(120);

/// Where Kite listens. Its folder is only readable by you.
pub fn socket(folder: &Path) -> PathBuf {
    folder.join("assistants.sock")
}

/// One use of a tool, as it goes to Kite.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Call {
    pub tool: String,
    pub arguments: Value,
    /// What the assistant calls itself.
    pub client: String,
}

/// What Kite says to it. A refusal is worded for the assistant to pass on.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reply {
    Done(String),
    Refused(String),
}

#[derive(Debug, PartialEq)]
enum Step {
    Nothing,
    Say(Value),
    Ask { id: Value, modern: bool, call: Call },
}

struct Session<'a> {
    /// As `tools/list` gives them.
    tools: &'a Value,
    instructions: &'a str,
    client: String,
}

fn failed(id: Value, code: i64, message: &str, data: Option<Value>) -> Step {
    let mut error = json!({"code": code, "message": message});
    if let Some(data) = data {
        error["data"] = data;
    }
    Step::Say(json!({"jsonrpc": "2.0", "id": id, "error": error}))
}

fn server() -> Value {
    json!({"name": "kite", "title": "Kite", "version": env!("CARGO_PKG_VERSION")})
}

fn result(id: Value, modern: bool, mut result: Value) -> Value {
    if modern {
        result["resultType"] = "complete".into();
        result["_meta"] = json!({SERVER: server()});
    }
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn answered(id: Value, modern: bool, reply: Reply) -> Value {
    let (text, refused) = match reply {
        Reply::Done(text) => (text, false),
        Reply::Refused(why) => (why, true),
    };
    result(id, modern, json!({"content": [{"type": "text", "text": text}], "isError": refused}))
}

/// The name goes into the activity list, so it is kept short and plain.
fn name_of(info: &Value) -> Option<String> {
    let name = info["title"].as_str().or(info["name"].as_str())?;
    let name: String = name.chars().filter(|c| c.is_alphanumeric() || " -_.".contains(*c)).take(40).collect();
    Some(name.trim().to_string()).filter(|n| !n.is_empty())
}

impl Session<'_> {
    fn read(&mut self, line: &str) -> Step {
        let Ok(message) = serde_json::from_str::<Value>(line) else { return failed(Value::Null, -32700, "That isn't JSON.", None) };
        let Some(method) = message["method"].as_str() else {
            // Answers to questions Kite never asks.
            let answer = message.get("result").or(message.get("error")).is_some();
            return if answer { Step::Nothing } else { failed(Value::Null, -32600, "That isn't a request.", None) };
        };
        // Without an ID it is only for information.
        let Some(id) = message.get("id").filter(|id| !id.is_null()).cloned() else { return Step::Nothing };
        let params = &message["params"];
        let modern = match params["_meta"][VERSION].as_str() {
            Some(MODERN) => true,
            Some(version) if EARLIER.contains(&version) => false,
            Some(version) => {
                let supported: Vec<&str> = [MODERN].into_iter().chain(EARLIER).collect();
                return failed(id, -32022, "Unsupported protocol version", Some(json!({"supported": supported, "requested": version})));
            }
            None => false,
        };
        if let Some(name) = name_of(&params["_meta"][CLIENT]).or_else(|| name_of(&params["clientInfo"])) {
            self.client = name;
        }
        let abilities = json!({"tools": {}});
        match method {
            "initialize" => {
                let asked = params["protocolVersion"].as_str().unwrap_or_default();
                let version = EARLIER.into_iter().find(|v| *v == asked).unwrap_or(EARLIER[0]);
                Step::Say(result(id, false, json!({"protocolVersion": version, "capabilities": abilities, "serverInfo": server(), "instructions": self.instructions})))
            }
            // Only ever asked by those that know the newer way.
            "server/discover" => Step::Say(result(id, true, json!({"supportedVersions": [MODERN], "capabilities": abilities, "instructions": self.instructions, "ttlMs": 3_600_000, "cacheScope": "private"}))),
            "ping" => Step::Say(result(id, modern, json!({}))),
            "tools/list" => {
                let mut list = json!({"tools": self.tools});
                if modern {
                    (list["ttlMs"], list["cacheScope"]) = (3_600_000.into(), "private".into());
                }
                Step::Say(result(id, modern, list))
            }
            "tools/call" => {
                let tool = params["name"].as_str().unwrap_or_default();
                if !self.tools.as_array().is_some_and(|all| all.iter().any(|t| t["name"] == tool)) {
                    return failed(id, -32602, "Kite has no such tool.", None);
                }
                let arguments = params.get("arguments").filter(|a| a.is_object()).cloned().unwrap_or_else(|| Map::new().into());
                Step::Ask { id, modern, call: Call { tool: tool.into(), arguments, client: self.client.clone() } }
            }
            _ => failed(id, -32601, "Kite doesn't know that method.", None),
        }
    }
}

/// Speaks with one assistant until it hangs up. A slow tool doesn't hold up the others.
pub fn serve(input: impl BufRead, output: impl Write + Send, tools: &Value, instructions: &str, ask: impl Fn(Call) -> Reply + Sync) -> std::io::Result<()> {
    let output = Mutex::new(output);
    // One message per line. JSON writes the line breaks inside texts as `\n`.
    let say = |message: &Value| -> std::io::Result<()> {
        let mut output = output.lock().unwrap_or_else(|e| e.into_inner());
        output.write_all(format!("{message}\n").as_bytes())?;
        output.flush()
    };
    let mut session = Session { tools, instructions, client: "An assistant".into() };
    std::thread::scope(|threads| {
        for line in input.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            match session.read(&line) {
                Step::Nothing => {}
                Step::Say(message) => say(&message)?,
                Step::Ask { id, modern, call } => {
                    let (say, ask) = (&say, &ask);
                    // If the assistant is gone, there is nobody to tell.
                    threads.spawn(move || say(&answered(id, modern, ask(call))));
                }
            }
        }
        Ok(())
    })
}

/// Passes a call to the Kite that is running.
pub fn pass_on(socket: &Path, call: &Call) -> Reply {
    let Ok(stream) = UnixStream::connect(socket) else {
        return Reply::Refused("Kite isn't open. Ask the user to open Kite, then try again.".into());
    };
    exchange(stream, call).unwrap_or_else(|_| Reply::Refused("Kite didn't answer. It may have been closed, so check whether a change was made before you repeat it.".into()))
}

fn exchange(mut stream: UnixStream, call: &Call) -> std::io::Result<Reply> {
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.write_all(format!("{}\n", serde_json::to_string(call)?).as_bytes())?;
    let mut line = String::new();
    BufReader::new(stream.take(LONGEST)).read_line(&mut line)?;
    Ok(serde_json::from_str(&line)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk(lines: &[Value], ask: impl Fn(Call) -> Reply + Sync) -> Vec<Value> {
        let input = lines.iter().map(|l| format!("{l}\n")).collect::<String>();
        let mut output = vec![];
        serve(input.as_bytes(), &mut output, &json!([{"name": "look"}]), "Be kind.", ask).unwrap();
        String::from_utf8(output).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    fn echo(call: Call) -> Reply {
        Reply::Done(format!("{} {} for {}", call.tool, call.arguments, call.client))
    }

    #[test]
    fn earlier_assistants_shake_hands_first() {
        let said = talk(&[
            json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "claude-code", "version": "2"}}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
            json!({"jsonrpc": "2.0", "id": "two", "method": "tools/call", "params": {"name": "look", "arguments": {"at": "line\nbreak"}}}),
        ], echo);
        assert_eq!(said.len(), 3, "nothing is said to a notification");
        assert_eq!(said[0]["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(said[0]["result"]["instructions"], "Be kind.");
        assert_eq!(said[1]["result"], json!({"tools": [{"name": "look"}]}));
        assert_eq!(said[2]["id"], "two");
        assert_eq!(said[2]["result"], json!({"content": [{"type": "text", "text": "look {\"at\":\"line\\nbreak\"} for claude-code"}], "isError": false}));
        let unknown = talk(&[json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "1999-01-01"}})], echo);
        assert_eq!(unknown[0]["result"]["protocolVersion"], EARLIER[0]);
    }

    #[test]
    fn later_ones_say_their_version_every_time() {
        let meta = |version: &str| json!({VERSION: version, CLIENT: {"name": "ChatGPT"}});
        let said = talk(&[
            json!({"jsonrpc": "2.0", "id": 1, "method": "server/discover", "params": {"_meta": meta(MODERN)}}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {"_meta": meta(MODERN)}}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list", "params": {"_meta": meta("2099-01-01")}}),
            json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"_meta": meta(MODERN), "name": "look"}}),
        ], echo);
        assert_eq!(said[0]["result"]["supportedVersions"], json!([MODERN]));
        assert!(said[0]["result"]["_meta"][SERVER]["name"] == "kite" && said[1]["result"]["resultType"] == "complete");
        assert_eq!((&said[2]["error"]["code"], &said[2]["error"]["data"]["requested"]), (&json!(-32022), &json!("2099-01-01")));
        assert_eq!(said[3]["result"]["content"][0]["text"], "look {} for ChatGPT");
    }

    #[test]
    fn nonsense_gets_an_error_and_the_talk_goes_on() {
        let mut output = vec![];
        let input = "not json\n\n[]\n{\"id\":5,\"result\":{}}\n{\"id\":6,\"method\":\"tools/call\",\"params\":{\"name\":\"delete_everything\"}}\n{\"id\":7,\"method\":\"resources/list\"}\n{\"id\":8,\"method\":\"ping\"}\n";
        serve(input.as_bytes(), &mut output, &json!([]), "", |_| panic!("must not reach Kite")).unwrap();
        let said: Vec<Value> = String::from_utf8(output).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(said.iter().map(|m| m["error"]["code"].as_i64().unwrap_or(0)).collect::<Vec<_>>(), [-32700, -32600, -32602, -32601, 0]);
    }

    #[test]
    fn names_cannot_disturb_the_activity_list() {
        assert_eq!(name_of(&json!({"name": "a<b>\n\"c\""})).unwrap(), "abc");
        assert_eq!(name_of(&json!({"name": "x".repeat(99)})).unwrap().len(), 40);
        assert_eq!(name_of(&json!({"name": "\n"})), None);
    }

    #[test]
    fn calls_reach_kite_through_its_socket_and_a_closed_kite_is_explained() {
        let dir = tempfile::tempdir().unwrap();
        let path = socket(dir.path());
        let call = Call { tool: "look".into(), arguments: json!({"at": 1}), client: "test".into() };
        assert!(matches!(pass_on(&path, &call), Reply::Refused(why) if why.contains("isn't open")));
        let kite = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let answering = std::thread::spawn(move || {
            for reply in [Some(Reply::Done("a\nb".into())), None] {
                let (stream, _) = kite.accept().unwrap();
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                assert_eq!(serde_json::from_str::<Call>(&line).unwrap().tool, "look");
                if let Some(reply) = reply {
                    writeln!(&stream, "{}", serde_json::to_string(&reply).unwrap()).unwrap();
                }
            }
        });
        assert_eq!(pass_on(&path, &call), Reply::Done("a\nb".into()));
        assert!(matches!(pass_on(&path, &call), Reply::Refused(why) if why.contains("didn't answer")), "it closed halfway");
        answering.join().unwrap();
    }
}
