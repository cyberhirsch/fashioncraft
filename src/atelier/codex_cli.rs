//! Codex supplies decisions. The existing conversation loop validates and executes every
//! garment tool in the open window, retaining history and handling screenshots as usual.
use fashioncraft::assistant::Transport;
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::{self, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

pub(super) struct Cli<'a>(pub &'a AtomicBool);

fn executable() -> PathBuf {
    if let Some(path) = std::env::var_os("FASHIONCRAFT_CODEX") {
        return path.into();
    }
    let name = if cfg!(windows) { "codex.exe" } else { "codex" };
    if let Some(paths) = std::env::var_os("PATH")
        && let Some(path) = std::env::split_paths(&paths)
            .map(|p| p.join(name))
            .find(|p| p.is_file())
    {
        return path;
    }
    for path in [
        "/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex",
        "/Applications/Codex.app/Contents/Resources/codex",
        "/opt/homebrew/bin/codex",
        "/usr/local/bin/codex",
    ] {
        if Path::new(path).is_file() {
            return path.into();
        }
    }
    name.into()
}

/// What Codex reads before the conversation. Codex is an agent with tools of its own (a
/// shell, files), all turned off here; FashionCraft's tools are not among them and must not
/// look as if they were: given as the JSON request, they read as native functions Codex does
/// not have, and it answered "No puedo acceder a las herramientas de FashionCraft". They are
/// used only by filling in the structured reply, and the instructions say so.
fn instructions(tools: &[String], screenshots: usize) -> String {
    let pictures = if screenshots > 0 {
        " The screenshots the conversation mentions are attached to this message as images, in \
         order."
    } else {
        ""
    };
    format!(
        "You are the FashionCraft assistant. FashionCraft is a desktop app for drafting sewing \
         patterns and draping them on a 3D avatar, open in front of the person now. Follow the \
         SYSTEM message below; the conversation so far comes after the tool list.{pictures}\n\n\
         FashionCraft's tools ARE available to you in this turn, but only through your \
         structured reply: fill in its \"tool\" field with a tool's name and its \"arguments\" \
         field with the tool's arguments as a JSON object encoded as a string. They are not \
         native tools or function calls, and you have none of those here: never call a tool \
         natively, run commands, read files or search the web. FashionCraft runs the tool you \
         name in the open window and sends you its result in the next request. One tool per \
         reply. When the job is done, or you must ask the person something, set \"tool\" to \
         \"\" and \"arguments\" to \"{{}}\" and write the answer in \"text\". Never tell the \
         person that you cannot use FashionCraft's tools or cannot simulate: simulate, \
         screenshot and the others are listed below, and more_tools and use_tool reach the \
         rest.\n\nThe tool field takes one of: {}.\n\n",
        tools.join(", ")
    )
}

fn prompt(dir: &Path, body: &Value, command: &mut Command) -> io::Result<File> {
    let mut history = super::cli_process::history(body);
    let mut n = 0;
    for msg in history["messages"].as_array_mut().into_iter().flatten() {
        for part in msg["content"].as_array_mut().into_iter().flatten() {
            if part["type"] != "image_url" {
                continue;
            }
            let bytes = part["image_url"]["url"]
                .as_str()
                .and_then(|url| url.split_once(","))
                .and_then(|(_, data)| fashioncraft::agent::unbase64(data))
                .ok_or_else(|| io::Error::other("Invalid FashionCraft screenshot"))?;
            n += 1;
            let path = dir.join(format!("view-{n}.png"));
            fs::write(&path, bytes)?;
            command.arg("--image").arg(path);
            *part = json!({"type":"text","text":format!("Attached screenshot {n}")});
        }
    }
    let mut file = super::cli_process::tempfile()?;
    // The conversation as compacted plain text (as for Antigravity): the system message, one line
    // per tool, then each turn with superseded verbose read-only payloads compacted.
    file.write_all(instructions(&super::cli_process::tool_names(&history), n).as_bytes())?;
    file.write_all(super::cli_process::transcript(&history).as_bytes())?;
    file.rewind()?;
    Ok(file)
}

impl Transport for Cli<'_> {
    fn post(&mut self, _: &str, _: &[(&str, String)], body: &Value) -> Result<Value, String> {
        self.run(&executable(), body).map_err(|e| e.to_string())
    }
}

impl Cli<'_> {
    fn run(&self, executable: &Path, body: &Value) -> io::Result<Value> {
        let dir = super::cli_process::tempdir()?;
        let schema = dir.path().join("response.schema.json");
        let answer = dir.path().join("answer.json");
        // The reply can name only the tools this request declares.
        let tools = super::cli_process::tool_names(body);
        fs::write(
            &schema,
            super::cli_process::schema_with_tools(&tools).to_string(),
        )?;
        let mut command = Command::new(executable);
        super::cli_process::isolate_temp(&mut command, dir.path());
        command
            .args([
                "exec",
                "--ignore-user-config",
                "--ephemeral",
                "--skip-git-repo-check",
                "--sandbox",
                "read-only",
                "--disable",
                "shell_tool",
                "--disable",
                "plugins",
                "-c",
                "web_search=\"disabled\"",
                "-c",
                "forced_login_method=\"chatgpt\"",
                "--json",
                "--output-schema",
            ])
            .arg(schema)
            .arg("--output-last-message")
            .arg(&answer);
        if let Some(model) = body["model"].as_str().filter(|s| !s.is_empty()) {
            command.arg("--model").arg(model);
        }
        if let Some(effort) = super::cli_process::effort(body) {
            command
                .arg("-c")
                .arg(format!("model_reasoning_effort=\"{effort}\""));
        }
        let input = prompt(dir.path(), body, &mut command)?;
        let mut errors = super::cli_process::tempfile()?;
        // Its JSON events go to a file: when it fails, that is where it says why.
        let mut events = super::cli_process::tempfile()?;
        let mut child = command.arg("-").stdin(input).stdout(events.try_clone()?)
            .stderr(errors.try_clone()?).spawn().map_err(|e| io::Error::other(format!("Could not start Codex CLI: {e}. Install Codex CLI or set FASHIONCRAFT_CODEX to its executable.")))?;
        if let Err(error) = super::cli_process::wait(&mut child, &mut errors, self.0, "Codex") {
            return Err(match super::cli_process::json_errors(&mut events) {
                Some(said) if !error.to_string().contains(&said) => {
                    io::Error::other(format!("{error} ({said})"))
                }
                _ => error,
            });
        }
        let reply: Value = serde_json::from_slice(&fs::read(answer)?)?;
        let mut answer = super::cli_process::response(&reply, body)?;
        super::cli_process::attach_usage(&mut answer, &mut events);
        // A final answer that says the tools are out of reach: Codex's own events go to the
        // conversation's log, to see what it was thinking.
        if reply["tool"].as_str().is_some_and(str::is_empty)
            && super::cli_process::claims_no_tools(reply["text"].as_str().unwrap_or_default())
        {
            answer["x_cli_log"] = json!({
                "why": "the reply says FashionCraft's tools are out of reach",
                "events": super::cli_process::log_excerpt(&mut events),
            });
        }
        Ok(answer)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use fashioncraft::agent::ToolResult;
    use fashioncraft::assistant::{Conversation, Provider, Settings};
    use std::os::unix::fs::PermissionsExt;

    struct StandIn(PathBuf);
    impl Transport for StandIn {
        fn post(&mut self, _: &str, _: &[(&str, String)], body: &Value) -> Result<Value, String> {
            Cli(&AtomicBool::new(false))
                .run(&self.0, body)
                .map_err(|e| e.to_string())
        }
    }

    #[test]
    fn cli_gets_the_result_from_the_window_before_answering() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("codex");
        fs::write(
            &exe,
            r#"#!/bin/sh
while [ "$1" != "--output-last-message" ]; do shift || exit 2; done
out=$2
if grep -q 'verified scene result' ; then
  echo '{"text":"Two pieces","tool":"","arguments":"{}"}' > "$out"
else
  echo '{"text":"","tool":"scene_summary","arguments":"{}"}' > "$out"
fi
"#,
        )
        .unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
        let settings = Settings {
            provider: Provider::CodexCli,
            model: String::new(),
            base_url: String::new(),
            api_key: String::new(),
            pause_every: 0,
        };
        let mut conversation = Conversation::new(settings.provider);
        let mut calls = Vec::new();
        conversation
            .turn(
                &settings,
                "What pieces are open?",
                &mut StandIn(exe),
                &mut |name, _| {
                    calls.push(name.to_owned());
                    ToolResult::text("verified scene result")
                },
                &mut |_| {},
                &|| false,
            )
            .unwrap();
        assert_eq!(calls, ["scene_summary"]);
        assert_eq!(
            conversation.messages().last().unwrap()["content"],
            "Two pieces"
        );
    }

    #[test]
    fn codex_is_told_its_tools_are_the_structured_reply_and_can_only_name_them() {
        let body = json!({
            "model": "",
            "tools": [
                {"type": "function", "function": {"name": "simulate", "description": "Simulate.",
                    "parameters": {"type": "object", "properties": {"seconds": {"type": "number"}}}}},
                {"type": "function", "function": {"name": "use_tool", "description": "Run another tool.",
                    "parameters": {"type": "object", "properties": {"name": {"type": "string"}}}}}
            ],
            "messages": [
                {"role": "system", "content": "You are FashionCraft's assistant."},
                {"role": "user", "content": "crea un camisón"}
            ]
        });
        let dir = tempfile::tempdir().unwrap();
        let mut file = prompt(dir.path(), &body, &mut Command::new("codex")).unwrap();
        let mut text = String::new();
        io::Read::read_to_string(&mut file, &mut text).unwrap();
        assert!(text.contains("FashionCraft's tools ARE available to you in this turn"));
        assert!(text.contains("not native tools or function calls"));
        assert!(text.contains("The tool field takes one of: simulate, use_tool."));
        assert!(text.contains("SYSTEM\nYou are FashionCraft's assistant."));
        assert!(text.contains("- simulate(seconds?: number): Simulate."));
        assert!(text.contains("PERSON: crea un camisón"));
        // Not the JSON request: no function objects that read as native tools.
        assert!(!text.contains("\"type\":\"function\""));
    }

    #[test]
    fn a_reply_that_says_the_tools_are_out_of_reach_keeps_codexs_log() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("codex");
        fs::write(
            &exe,
            r#"#!/bin/sh
schema=""
for a in "$@"; do [ "$prev" = "--output-schema" ] && schema="$a"; prev="$a"; done
cp "$schema" "$(dirname "$0")/schema.json"
while [ "$1" != "--output-last-message" ]; do shift || exit 2; done
echo '{"type":"thread.started","thread_id":"t1"}'
echo '{"type":"item.completed","item":{"type":"reasoning","text":"no tools here"}}'
echo '{"text":"No puedo acceder a las herramientas de FashionCraft en este turno.","tool":"","arguments":"{}"}' > "$2"
"#,
        )
        .unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
        let body = json!({"model": "", "messages": [{"role": "user", "content": "crea un camisón"}],
            "tools": [{"type": "function", "function": {"name": "garment_spec", "parameters": {}}}]});
        let answer = Cli(&AtomicBool::new(false)).run(&exe, &body).unwrap();
        let log = answer["x_cli_log"]["events"].as_str().unwrap();
        assert!(
            log.contains("thread.started") && log.contains("no tools here"),
            "{log}"
        );
        // The schema Codex got names the declared tools.
        let schema: Value =
            serde_json::from_str(&fs::read_to_string(dir.path().join("schema.json")).unwrap())
                .unwrap();
        assert_eq!(
            schema["properties"]["tool"]["enum"],
            json!(["", "garment_spec"])
        );
    }

    #[test]
    fn the_second_turn_remembers_the_first() {
        super::super::cli_process::check_two_turns(
            fashioncraft::assistant::Provider::CodexCli,
            Some("model_reasoning_effort=\"low\""),
            r#"while [ "$1" != "--output-last-message" ]; do shift || exit 2; done
echo "$answer" > "$2""#,
            &mut |exe| Box::new(StandIn(exe)),
        );
    }
}
