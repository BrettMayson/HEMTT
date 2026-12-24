//! Event handlers: the events a command can add, and what they pass to the code.
//!
//! Works on the tokens of the open buffer, as the names are completed while
//! the code around them is still being written.

use arma3_wiki::model::{EventHandlerNamespace, Param, ParsedEventHandler};
use hemtt_sqf::parser::database::Database;
use tower_lsp::lsp_types::{
    CompletionItem, CompletionItemKind, CompletionTextEdit, Documentation, InsertTextFormat,
    MarkupContent, MarkupKind, TextEdit,
};

use super::hover::{WIKI, markdown, markdown_locality, markdown_param, markdown_since};
use crate::{
    lexer::{Kind, Token},
    text,
};

type Event<'a> = (EventHandlerNamespace, &'a ParsedEventHandler);

/// The kinds of events the string at `index` can name, when it is where a
/// command such as `addEventHandler` takes the event.
fn namespaces(source: &str, tokens: &[Token], index: usize) -> Option<Vec<EventHandlerNamespace>> {
    command(source, tokens, index).map(|(namespaces, _)| namespaces)
}

/// [`namespaces`], with the command.
fn command<'a>(
    source: &'a str,
    tokens: &[Token],
    index: usize,
) -> Option<(Vec<EventHandlerNamespace>, &'a str)> {
    let before = |n: usize| index.checked_sub(n).and_then(|i| tokens.get(i));
    let command = |token: &Token| (token.kind == Kind::Word).then(|| token.text(source));
    let is_user_action = |name: &&str| name.to_lowercase().ends_with("useractioneventhandler");
    let (bracket, name) = if before(1)?.is_punct(',') {
        // `addUserActionEventHandler [action, event, code]`
        (before(3)?, command(before(4)?).filter(is_user_action)?)
    } else {
        (
            before(1)?,
            command(before(2)?).filter(|name| !is_user_action(name))?,
        )
    };
    let namespaces = EventHandlerNamespace::by_command(name);
    (bracket.is_punct('[') && !namespaces.is_empty()).then_some((namespaces, name))
}

/// If a command adds the code given after the event. `removeEventHandler`
/// takes an index there, and `setMusicEventHandler` a string.
fn adds_code(command: &str) -> bool {
    command.to_lowercase().contains("add")
}

/// A string without its quotes, also when it isn't closed yet.
fn unquoted(raw: &str) -> &str {
    let inner = raw.get(1..).unwrap_or_default();
    raw.chars()
        .next()
        .and_then(|quote| inner.strip_suffix(quote))
        .unwrap_or(inner)
}

fn find<'a>(
    database: &'a Database,
    namespaces: &[EventHandlerNamespace],
    name: &str,
) -> Vec<Event<'a>> {
    all(database, namespaces)
        .into_iter()
        .filter(|(_, event)| event.id().eq_ignore_ascii_case(name))
        .collect()
}

fn all<'a>(database: &'a Database, namespaces: &[EventHandlerNamespace]) -> Vec<Event<'a>> {
    namespaces
        .iter()
        .filter_map(|ns| Some((*ns, database.wiki().event_handlers().get(ns)?)))
        .flat_map(|(ns, events)| events.iter().map(move |event| (ns, event)))
        .collect()
}

/// Documentation of the event named by the string at `index`.
pub fn hover(database: &Database, source: &str, tokens: &[Token], index: usize) -> Option<String> {
    let token = tokens.get(index).filter(|t| t.kind == Kind::String)?;
    let events = find(
        database,
        &namespaces(source, tokens, index)?,
        unquoted(token.text(source)),
    );
    (!events.is_empty()).then(|| {
        events
            .into_iter()
            .map(event_markdown)
            .collect::<Vec<_>>()
            .join("\n\n---\n\n")
    })
}

/// The events that can be named in the string at `index`, which the cursor
/// is in. Picking one in a call that isn't written yet writes the rest of it:
/// the code, with `params` for what the event passes.
pub fn name_completions(
    database: &Database,
    source: &str,
    tokens: &[Token],
    index: usize,
) -> Option<Vec<CompletionItem>> {
    let token = tokens.get(index).filter(|t| t.kind == Kind::String)?;
    let (namespaces, command) = command(source, tokens, index)?;
    // a string that isn't closed yet runs on into the code after it
    let name = unquoted(token.text(source))
        .split(|c| !text::is_word_char(c))
        .next()
        .unwrap_or_default();
    let start = token.span.start + 1;
    let quote = token.text(source).chars().next().unwrap_or('"');
    let call = adds_code(command)
        .then(|| unwritten_end(source, start + name.len(), quote))
        .flatten();
    let end = call.unwrap_or(start + name.len());
    let range = text::range_at(source, &(start..end));
    let mut items: Vec<CompletionItem> = all(database, &namespaces)
        .into_iter()
        .map(|(ns, event)| {
            let (new_text, format) = call.map_or_else(
                || (event.id().to_string(), InsertTextFormat::PLAIN_TEXT),
                |_| (handler(event, quote), InsertTextFormat::SNIPPET),
            );
            CompletionItem {
                label: event.id().to_string(),
                kind: Some(CompletionItemKind::EVENT),
                detail: Some(format!("{} event", namespace_label(ns))),
                documentation: Some(documentation(event_markdown((ns, event)))),
                text_edit: Some(CompletionTextEdit::Edit(TextEdit { range, new_text })),
                insert_text_format: Some(format),
                ..Default::default()
            }
        })
        .collect();
    items.sort_by(|a, b| a.label.cmp(&b.label));
    Some(items)
}

/// Where the call ends when nothing of it is written after the event's name,
/// which ends at `name_end`: the rest of the line is at most what an editor
/// closes by itself, `"]`, and a `;`. `None` if there is more.
fn unwritten_end(source: &str, name_end: usize, quote: char) -> Option<usize> {
    let rest = source.get(name_end..)?;
    let line = rest.split('\n').next().unwrap_or_default();
    let written = line.trim_end();
    let closing = written.strip_prefix(quote).unwrap_or(written).trim_start();
    let closing = closing.strip_prefix(']').unwrap_or(closing).trim_start();
    let closing = closing.strip_prefix(';').unwrap_or(closing);
    closing.is_empty().then_some(name_end + written.len())
}

/// The rest of a call that adds a handler for `event`, as a snippet that
/// starts with the event's name.
fn handler(event: &ParsedEventHandler, quote: char) -> String {
    let params = variables(event).map_or_default(|names| format!("\tparams [{names}];\n"));
    format!(
        "{}{quote}, {{\n{params}\t$0\n}}];",
        snippet_text(event.id())
    )
}

/// Text that a snippet inserts as it is.
fn snippet_text(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('$', "\\$")
        .replace('}', "\\}")
}

/// `params` with everything the event passes, when the end of `tokens` is
/// directly in the code of an event handler.
pub fn params_completions(
    database: &Database,
    source: &str,
    tokens: &[Token],
) -> Vec<CompletionItem> {
    let mut open = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        match token.kind {
            Kind::Punct('{') => open.push(index),
            Kind::Punct('}') => {
                open.pop();
            }
            _ => {}
        }
    }
    // `"Event", {`
    let Some(name) = open
        .last()
        .filter(|&&brace| brace >= 2 && tokens[brace - 1].is_punct(','))
        .map(|brace| brace - 2)
        .filter(|&name| tokens[name].kind == Kind::String)
    else {
        return Vec::new();
    };
    let Some(namespaces) = namespaces(source, tokens, name) else {
        return Vec::new();
    };
    find(database, &namespaces, unquoted(tokens[name].text(source)))
        .into_iter()
        .filter_map(|(ns, event)| {
            let names = variables(event)?;
            let line = format!("params [{names}];");
            Some(CompletionItem {
                label: "params".to_string(),
                kind: Some(CompletionItemKind::SNIPPET),
                detail: Some(format!("{} {} event", event.id(), namespace_label(ns))),
                documentation: Some(documentation(format!("```sqf\n{line}\n```"))),
                insert_text: Some(line),
                insert_text_format: Some(InsertTextFormat::PLAIN_TEXT),
                // before the general snippet
                sort_text: Some("!params".to_string()),
                preselect: Some(true),
                ..Default::default()
            })
        })
        .collect()
}

/// The variables to give what the event passes, `"_unit", "_killer"`. `None`
/// if it passes nothing, or (`HitPart`) an array of hits that each have them.
fn variables(event: &ParsedEventHandler) -> Option<String> {
    let nested = event
        .examples()
        .iter()
        .any(|example| example.contains("forEach _this"));
    if nested || event.params().is_empty() {
        return None;
    }
    Some(
        event
            .params()
            .iter()
            .map(|param| {
                let name: String = param
                    .name()
                    .chars()
                    .filter(|c| text::is_word_char(*c))
                    .collect();
                format!("\"_{}\"", name.trim_start_matches('_'))
            })
            .collect::<Vec<_>>()
            .join(", "),
    )
}

const fn documentation(value: String) -> Documentation {
    Documentation::MarkupContent(MarkupContent {
        kind: MarkupKind::Markdown,
        value,
    })
}

const fn namespace_label(namespace: EventHandlerNamespace) -> &'static str {
    match namespace {
        EventHandlerNamespace::Standard => "object",
        EventHandlerNamespace::Multiplayer => "multiplayer",
        EventHandlerNamespace::Mission => "mission",
        EventHandlerNamespace::UserAction => "user action",
        EventHandlerNamespace::Projectile => "projectile",
        EventHandlerNamespace::Group => "group",
        EventHandlerNamespace::UserInterface => "UI",
        EventHandlerNamespace::Music => "music",
        EventHandlerNamespace::Eden => "Eden Editor",
    }
}

fn event_markdown((namespace, event): Event) -> String {
    let id = event.id();
    let page = match namespace {
        EventHandlerNamespace::Standard
        | EventHandlerNamespace::Projectile
        | EventHandlerNamespace::Group => format!("Arma_3:_Event_Handlers#{id}"),
        EventHandlerNamespace::Mission => format!("Arma_3:_Mission_Event_Handlers#{id}"),
        EventHandlerNamespace::UserInterface => format!("User_Interface_Event_Handlers#on{id}"),
        EventHandlerNamespace::Eden => "Arma_3:_Event_Handlers:_Eden_Editor".to_string(),
        EventHandlerNamespace::Multiplayer
        | EventHandlerNamespace::UserAction
        | EventHandlerNamespace::Music => "Arma_3:_Event_Handlers".to_string(),
    };
    let mut sections = vec![format!(
        "## {id}\n[BI Wiki]({WIKI}{page}) {} event\n\n{}{}{}",
        namespace_label(namespace),
        event.since().map_or_default(markdown_since),
        markdown_locality(event.argument_loc(), "Argument"),
        markdown_locality(event.effect_loc(), "Effect"),
    )];
    if !event.description().is_empty() {
        sections.push(markdown(id, event.description()));
    }
    if !event.params().is_empty() {
        let mut params = String::from("### Parameters\n");
        for param in event.params() {
            markdown_param(&mut params, id, &Param::Item(param.clone()));
        }
        sections.push(params);
    }
    for example in event.examples() {
        sections.push(format!("### Example\n```sqf\n{example}\n```"));
    }
    sections.join("\n\n---\n\n")
}

#[cfg(test)]
mod tests {
    use hemtt_sqf::parser::database::Database;

    use tower_lsp::lsp_types::{CompletionItem, CompletionTextEdit};

    use super::{hover, name_completions, params_completions};
    use crate::lexer::{Language, Token, lex};

    fn tokens(source: &str) -> Vec<Token> {
        lex(source, Language::Sqf)
    }

    fn completions(source: &str, cursor: usize) -> Option<Vec<CompletionItem>> {
        let tokens = tokens(source);
        let index = tokens
            .iter()
            .position(|t| t.span.start < cursor && cursor <= t.span.end)
            .expect("in a token");
        name_completions(&Database::a3(false), source, &tokens, index)
    }

    fn names(source: &str) -> Option<Vec<String>> {
        completions(source, source.len()).map(|items| items.into_iter().map(|i| i.label).collect())
    }

    /// The text of the completion of `event` with the cursor at `|`, and
    /// what the line is then.
    fn picked(line: &str, event: &str) -> String {
        let cursor = line.find('|').expect("a cursor");
        let source = line.replace('|', "");
        let item = completions(&source, cursor)
            .expect("in an event")
            .into_iter()
            .find(|item| item.label == event)
            .expect("the event");
        let Some(CompletionTextEdit::Edit(edit)) = item.text_edit else {
            panic!("an edit");
        };
        assert_eq!(edit.range.start.line, edit.range.end.line);
        let (start, end) = (
            edit.range.start.character as usize,
            edit.range.end.character as usize,
        );
        format!("{}{}{}", &source[..start], edit.new_text, &source[end..])
    }

    #[test]
    fn completes_the_events_of_the_command() {
        let standard = names("player addEventHandler [\"").expect("in an event");
        assert!(standard.iter().any(|n| n == "Killed"));
        assert!(standard.iter().any(|n| n == "UnitJoined"));
        assert!(!standard.iter().any(|n| n == "EntityKilled"));
        let mission = names("addMissionEventHandler [\"Ent").expect("in an event");
        assert!(mission.iter().any(|n| n == "EntityKilled"));
        assert!(!mission.iter().any(|n| n == "Killed"));
        let action =
            names("addUserActionEventHandler [\"ReloadMagazine\", \"").expect("in an event");
        assert!(action.iter().any(|n| n == "Activate"));
        assert_eq!(names("addUserActionEventHandler [\""), None);
        assert_eq!(names("player addEventHandler [\"Killed\", \""), None);
        assert_eq!(names("player setVariable [\""), None);
    }

    #[test]
    fn writes_the_rest_of_the_call() {
        let engine = "player addEventHandler [\"Engine\", {\n\tparams [\"_vehicle\", \"_engineState\"];\n\t$0\n}];";
        assert_eq!(picked("player addEventHandler [\"En|", "Engine"), engine);
        // what editors close by themselves
        assert_eq!(picked("player addEventHandler [\"En|\"]", "Engine"), engine);
        assert_eq!(
            picked("player addEventHandler [\"|\"];  ", "Engine"),
            format!("{engine}  ")
        );
        assert_eq!(
            picked("player addEventHandler ['|']", "Engine"),
            engine.replace("[\"Engine\"", "['Engine'")
        );
        // events that pass nothing, or an array of hits
        assert_eq!(
            picked("addMissionEventHandler [\"Loaded|", "Loaded"),
            "addMissionEventHandler [\"Loaded\", {\n\tparams [\"_saveType\"];\n\t$0\n}];"
        );
        assert_eq!(
            picked("player addEventHandler [\"HitPa|", "HitPart"),
            "player addEventHandler [\"HitPart\", {\n\t$0\n}];"
        );
        // only the name, once there is more of the call or it takes no code
        assert_eq!(
            picked("player addEventHandler [\"Kil|\", { hint 'x' }];", "Killed"),
            "player addEventHandler [\"Killed\", { hint 'x' }];"
        );
        assert_eq!(
            picked("player addEventHandler [\"Kil|\", FUNC(killed)];", "Killed"),
            "player addEventHandler [\"Killed\", FUNC(killed)];"
        );
        assert_eq!(
            picked("player removeEventHandler [\"Kil|", "Killed"),
            "player removeEventHandler [\"Killed"
        );
    }

    #[test]
    fn completes_params_in_the_handler() {
        let database = Database::a3(false);
        let params = |source: &str| {
            params_completions(&database, source, &tokens(source))
                .into_iter()
                .filter_map(|i| i.insert_text)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            params("player addEventHandler [\"Engine\", {\n    par"),
            ["params [\"_vehicle\", \"_engineState\"];"]
        );
        let none: [&str; 0] = [];
        // in other code in the handler, or after it
        assert_eq!(
            params("player addEventHandler [\"Engine\", { [1] call { par"),
            none
        );
        assert_eq!(params("player addEventHandler [\"Engine\", {}]; par"), none);
        // an array of hits
        assert!(
            !params("player addEventHandler [\"HitPart\", { par")
                .iter()
                .any(|line| line.contains("_shooter"))
        );
        assert_eq!(params("[\"Engine\", { par"), none);
    }

    #[test]
    fn hovers_an_event() {
        let database = Database::a3(false);
        let source = "player addEventHandler [\"Killed\", {}];";
        let tokens = tokens(source);
        let markdown = hover(&database, source, &tokens, 3).expect("an event");
        assert!(markdown.contains("Arma_3:_Event_Handlers#Killed"));
        assert!(markdown.contains("- `killer`: [Object]"), "{markdown}");
        assert_eq!(hover(&database, source, &tokens, 0), None);
    }
}
