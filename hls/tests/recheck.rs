//! Talks to the server like an editor does, while shared headers change on disk

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command},
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use url::Url;

const SCRIPTS: usize = 150;
/// Leaves `[, 1]` in every script
const BROKEN: &str = "#define FIRST\n";
const TIMEOUT: Duration = Duration::from_mins(1);

struct Editor {
    server: Child,
    input: TcpStream,
    output: BufReader<TcpStream>,
    root: PathBuf,
    /// How many diagnostics each file has
    diagnostics: HashMap<String, usize>,
}

impl Drop for Editor {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
        let _ = fs_err::remove_dir_all(&self.root);
    }
}

fn header(root: &Path, name: &str, content: &str) {
    fs_err::write(root.join("addons/main").join(name), content).expect("write header");
}

impl Editor {
    fn open(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("hemtt_{name}_{}", std::process::id()));
        fs_err::create_dir_all(root.join("addons/main")).expect("create project");
        fs_err::create_dir_all(root.join(".hemtt")).expect("create project");
        fs_err::write(
            root.join(".hemtt/project.toml"),
            "name = \"Test\"\nprefix = \"tst\"\n[version]\nmajor = 1\nminor = 0\npatch = 0\n",
        )
        .expect("write project");
        header(&root, "$PBOPREFIX$", "z\\tst\\addons\\main\n");
        header(&root, "config.cpp", "class CfgPatches {};\n");
        header(&root, "first.hpp", BROKEN);
        header(&root, "second.hpp", "#define SECOND 1\n");
        for i in 0..SCRIPTS {
            header(
                &root,
                &format!("fnc_{i}.sqf"),
                "#include \"first.hpp\"\n#include \"second.hpp\"\nsystemChat str [FIRST, SECOND];\n",
            );
        }

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("address").port();
        let server = Command::new(env!("CARGO_BIN_EXE_hemtt-language-server"))
            .arg(port.to_string())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("start server");
        let (stream, _) = listener.accept().expect("server connects");
        stream.set_read_timeout(Some(TIMEOUT)).expect("set timeout");
        let mut editor = Self {
            server,
            input: stream.try_clone().expect("clone"),
            output: BufReader::new(stream),
            root,
            diagnostics: HashMap::new(),
        };
        editor.send(&json!({"id": 1, "method": "initialize", "params": {"capabilities": {}}}));
        while editor.receive()["id"] != 1 {}
        editor.send(&json!({"method": "initialized", "params": {}}));
        editor
    }

    fn send(&mut self, message: &Value) {
        let mut message = message.clone();
        message["jsonrpc"] = json!("2.0");
        let body = message.to_string();
        write!(self.input, "Content-Length: {}\r\n\r\n{body}", body.len()).expect("send");
    }

    /// The next message, answering the server when it asks for the workspace
    fn receive(&mut self) -> Value {
        let mut length = 0;
        loop {
            let mut line = String::new();
            assert_ne!(self.output.read_line(&mut line).expect("read"), 0, "closed");
            if let Some(value) = line.strip_prefix("Content-Length: ") {
                length = value.trim().parse().expect("length");
            } else if line.trim().is_empty() {
                break;
            }
        }
        let mut body = vec![0; length];
        self.output.read_exact(&mut body).expect("read");
        let message: Value = serde_json::from_slice(&body).expect("json");
        if message["method"] == "workspace/workspaceFolders" {
            let uri = Url::from_directory_path(&self.root).expect("url");
            self.send(&json!({"id": message["id"], "result": [{"uri": uri, "name": "test"}]}));
        } else if message["method"] == "textDocument/publishDiagnostics" {
            let params = &message["params"];
            self.diagnostics.insert(
                params["uri"].as_str().expect("uri").to_string(),
                params["diagnostics"].as_array().expect("array").len(),
            );
        }
        message
    }

    /// Change headers on disk, and tell the server about all of them at once
    fn change(&mut self, headers: &[(&str, &str)]) {
        let changes: Vec<Value> = headers
            .iter()
            .map(|(name, content)| {
                header(&self.root, name, content);
                let uri = Url::from_file_path(self.root.join("addons/main").join(name));
                json!({"uri": uri.expect("url"), "type": 2})
            })
            .collect();
        self.send(&json!({
            "method": "workspace/didChangeWatchedFiles",
            "params": {"changes": changes}
        }));
        // enough to start checking, but not to finish
        std::thread::sleep(Duration::from_millis(30));
    }

    /// Wait until every script has diagnostics, or none does
    fn wait_for(&mut self, broken: bool) {
        let started = Instant::now();
        loop {
            let with = self
                .diagnostics
                .iter()
                .filter(|(uri, count)| uri.contains("fnc_") && **count > 0)
                .count();
            if with == if broken { SCRIPTS } else { 0 } {
                return;
            }
            assert!(started.elapsed() < TIMEOUT, "{with} have diagnostics");
            self.receive();
        }
    }
}

#[test]
fn last_change_of_a_shared_header_wins() {
    let mut editor = Editor::open("recheck");
    editor.wait_for(true);
    // each replaces a check of the one before that is still running
    for _ in 0..5 {
        editor.change(&[("first.hpp", BROKEN)]);
        editor.change(&[
            ("first.hpp", "#define FIRST 2\n"),
            ("second.hpp", "#define SECOND 2\n"),
        ]);
    }
    editor.wait_for(false);
    for _ in 0..5 {
        editor.change(&[("first.hpp", "#define FIRST 3\n")]);
        editor.change(&[("first.hpp", BROKEN)]);
    }
    editor.wait_for(true);
}
