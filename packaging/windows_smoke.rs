// Compiled by CI as a standalone mock lms.exe. No LM Studio installation needed.
fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    match args.as_str() {
        "ls --llm --json" => {
            println!(r#"[{{"modelKey":"example/portable","type":"llm","format":"gguf"}}]"#)
        }
        "ps --json" => println!(
            r#"[{{"modelKey":"example/portable","type":"llm","identifier":"instance","contextLength":4096,"status":"idle","queued":0,"parallel":1}}]"#
        ),
        "server status --json" => println!(r#"{{"running":false}}"#),
        _ => std::process::exit(2),
    }
}
