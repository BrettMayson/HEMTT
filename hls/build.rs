use arma3_wiki::Wiki;

const SPECIAL_COMMANDS: [&str; 11] = [
    "call",
    "callExtension",
    "compile",
    "compileFinal",
    "exec",
    "execFSM",
    "execVM",
    "private",
    "spawn",
    "true",
    "false",
];

const CHUNKS: usize = 4;

fn main() {
    let wiki = Wiki::load(true);

    let mut flow = Vec::with_capacity(500);
    let mut commands = Vec::with_capacity(3000);

    for command in wiki.commands().raw().values() {
        let name = command.name();
        if name.contains(' ') || name.contains('%') || name.contains('_') || name.contains('+') {
            continue;
        }
        if !name.is_ascii() {
            continue;
        }
        let dest = if command.groups().iter().any(|x| x == "Program Flow") {
            &mut flow
        } else {
            &mut commands
        };
        dest.push(command.name());
    }

    commands.retain(|x| !SPECIAL_COMMANDS.contains(x));
    commands.sort_unstable();
    let commands = commands.into_iter().map(regex_escape).collect::<Vec<_>>();

    let content =
        fs_err::read_to_string("languages-src/sqf.json").expect("Failed to read sqf.json");
    let mut content = content.replace("$flow$", &flow.join("|"));
    let chunked = commands.len() / CHUNKS;
    for i in 0..CHUNKS {
        let start = i * chunked;
        // the last chunk takes the remainder the division left over
        let end = if i == CHUNKS - 1 {
            commands.len()
        } else {
            (i + 1) * chunked
        };
        content = content.replace(
            &format!("$commands{}$", i + 1),
            &commands[start..end].join("|"),
        );
    }
    fs_err::write("languages/sqf.json", content).expect("Failed to write sqf.json");
}

fn regex_escape(s: &str) -> String {
    s.replace(
        [
            '\\', '.', '*', '+', '?', '(', ')', '[', ']', '{', '}', '^', '$', '|',
        ],
        "\\\\$&",
    )
}
