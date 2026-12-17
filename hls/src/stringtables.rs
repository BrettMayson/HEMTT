//! Localized strings: the project's own `stringtable.xml`s and the game's.
//!
//! A string is written as its key, `"STR_prefix_addon_name"` in SQF and
//! `"$STR_prefix_addon_name"` or `$STR_prefix_addon_name` in config, or with
//! the CBA macros:
//!
//! | Written as | Means |
//! | --- | --- |
//! | `LSTRING(x)`, `LLSTRING(x)`, `CSTRING(x)` | string `x` of this addon |
//! | `ELSTRING(a,x)`, `LELSTRING(a,x)`, `ECSTRING(a,x)` | string `x` of addon `a` |

use std::{
    fmt::Write,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
    sync::{Arc, LazyLock},
};

use arma3_wiki::stringtables::Stringtables;
use dashmap::DashMap;
use hemtt_sqf::parser::database::Database;
use hemtt_stringtable::{Package, Project};
use hemtt_workspace::WorkspacePath;
use regex::Regex;
use tower_lsp::lsp_types::{
    CompletionItem, CompletionItemKind, CompletionList, CompletionResponse, CompletionTextEdit,
    Documentation, GotoDefinitionResponse, Hover, HoverContents, Location, MarkupContent,
    MarkupKind, Position, Range as LspRange, TextEdit,
};
use tracing::warn;
use url::Url;

use crate::{
    files::FileCache,
    lexer::Language,
    lint,
    sqf::SqfAnalyzer,
    text,
    workspace::{EditorWorkspace, EditorWorkspaces},
};

/// The most keys to suggest at once, the game has tens of thousands.
const MAX_COMPLETIONS: usize = 200;

/// The translations of a string, `(language, text)`, the original first.
type Translations = Vec<(String, String)>;

/// A string in one of the project's `stringtable.xml`s.
#[derive(Debug)]
struct Entry {
    id: String,
    translations: Translations,
    /// Where the key is in the file
    range: LspRange,
}

#[derive(Debug)]
struct Table {
    path: WorkspacePath,
    entries: Vec<Entry>,
}

impl Table {
    fn read(path: &WorkspacePath) -> Option<Self> {
        fn collect(project: &Project, package: &Package, entries: &mut Vec<Entry>) {
            for key in package.keys() {
                let range = project
                    .keys()
                    .get(&key.id().to_lowercase())
                    .and_then(|positions| positions.first())
                    .map_or_default(|position| {
                        let at = |line: usize, column: usize| {
                            Position::new(
                                text::to_u32(line.saturating_sub(1)),
                                text::to_u32(column.saturating_sub(1)),
                            )
                        };
                        let (start, end) = (position.start(), position.end());
                        LspRange::new(
                            at(start.line(), start.column()),
                            at(end.line(), end.column()),
                        )
                    });
                entries.push(Entry {
                    id: key.id().to_string(),
                    translations: key
                        .as_list()
                        .into_iter()
                        .filter_map(|(language, text)| {
                            Some((language.to_string(), unescape(text?)))
                        })
                        .collect(),
                    range,
                });
            }
            for container in package.containers() {
                collect(project, container, entries);
            }
        }
        let project = Project::read(path.clone())
            .inspect_err(|e| warn!("failed to read {path}: {e}"))
            .ok()?;
        let mut entries = Vec::new();
        for package in project.packages() {
            collect(&project, package, &mut entries);
        }
        Some(Self {
            path: path.clone(),
            entries,
        })
    }
}

/// Text as it is shown, [`Project`] keeps it as it is written in the file.
fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// A hash of the file that was read, and what was in it.
type CachedTable = (u64, Option<Arc<Table>>);

/// The strings of every addon in the workspace. Files are only parsed again
/// once they change; one that is broken keeps the strings it had.
fn project_tables(workspace: &EditorWorkspace) -> Vec<Arc<Table>> {
    static TABLES: LazyLock<DashMap<WorkspacePath, CachedTable>> = LazyLock::new(DashMap::new);

    let mut tables = Vec::new();
    for folder in ["addons", "optionals"] {
        let Ok(addons) = fs_err::read_dir(workspace.root_disk().join(folder)) else {
            continue;
        };
        let mut addons: Vec<_> = addons
            .flatten()
            .filter(|addon| addon.path().join("stringtable.xml").is_file())
            .map(|addon| addon.file_name().to_string_lossy().to_string())
            .collect();
        addons.sort();
        for addon in addons {
            let Ok(path) = workspace
                .root()
                .join(format!("{folder}/{addon}/stringtable.xml"))
            else {
                continue;
            };
            let Ok(content) = path.read_to_string() else {
                continue;
            };
            let mut hasher = DefaultHasher::new();
            content.hash(&mut hasher);
            let hash = hasher.finish();
            let cached = TABLES.get(&path).map(|entry| entry.value().clone());
            let table = match cached {
                Some((of, table)) if of == hash => table,
                previous => {
                    let table = Table::read(&path)
                        .map(Arc::new)
                        .or_else(|| previous.and_then(|(_, table)| table));
                    TABLES.insert(path, (hash, table.clone()));
                    table
                }
            };
            tables.extend(table);
        }
    }
    tables
}

fn find_entry<'a>(tables: &'a [Arc<Table>], id: &str) -> Option<(&'a Table, &'a Entry)> {
    tables.iter().find_map(|table| {
        let entry = table
            .entries
            .iter()
            .find(|entry| entry.id.eq_ignore_ascii_case(id))?;
        Some((table.as_ref(), entry))
    })
}

/// The key of the string written at byte `offset` of `text`, and its range.
fn key_at(
    text: &str,
    offset: usize,
    prefix: Option<&str>,
    addon: Option<&str>,
) -> Option<(String, Range<usize>)> {
    static MACRO: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"\b(?:(?:LL?|C)STRING\(\s*(\w+)\s*\)|(?:L?EL|EC)STRING\(\s*(\w+)\s*,\s*(\w+)\s*\))",
        )
        .expect("valid regex")
    });

    let line_start = text::line_before(text, offset);
    let line_start = offset.min(text.len()) - line_start.len();
    let line = text[line_start..].lines().next().unwrap_or_default();
    let at = offset - line_start;
    for caps in MACRO.captures_iter(line) {
        let range = caps.get(0).expect("group 0 always matches").range();
        if range.start <= at && at <= range.end {
            let (addon, name) = if let Some(name) = caps.get(1) {
                (addon?, name)
            } else {
                (caps.get(2)?.as_str(), caps.get(3)?)
            };
            return Some((
                format!("{}{}", macro_prefix(prefix?, addon), name.as_str()),
                line_start + range.start..line_start + range.end,
            ));
        }
    }
    let start = at - trailing_word(&line[..at]).len();
    let word = line[start..]
        .split(|c| !text::is_word_char(c))
        .next()
        .unwrap_or_default();
    is_key(word).then(|| {
        (
            word.to_string(),
            line_start + start..line_start + start + word.len(),
        )
    })
}

/// What the keys made by the macros for `addon` start with.
fn macro_prefix(prefix: &str, addon: &str) -> String {
    format!("STR_{prefix}_{addon}_")
}

fn is_key(word: &str) -> bool {
    starts_with(word, "str_")
}

fn starts_with(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

/// The identifier characters `text` ends with.
fn trailing_word(text: &str) -> &str {
    let start = text
        .char_indices()
        .rev()
        .take_while(|(_, c)| text::is_word_char(*c))
        .last()
        .map_or(text.len(), |(i, _)| i);
    &text[start..]
}

/// The game's strings. Reading them takes a moment the first time, and they
/// are empty when the wiki data could not be downloaded.
async fn with_game<T: Send + 'static>(
    workspace: &EditorWorkspace,
    read: impl FnOnce(&Stringtables) -> T + Send + 'static,
) -> Option<T> {
    let database: Arc<Database> = SqfAnalyzer::get().get_database(workspace).ok()?;
    tokio::task::spawn_blocking(move || read(database.wiki().stringtables()))
        .await
        .ok()
}

struct Request {
    workspace: EditorWorkspace,
    source: WorkspacePath,
    text: String,
    offset: usize,
}

impl Request {
    async fn new(url: &Url, position: Position) -> Option<Self> {
        Language::from_url(url)?;
        let text = FileCache::get().text(url)?;
        let offset = text::offset_at(&text, position);
        let workspace = EditorWorkspaces::get().guess_workspace_retry(url).await?;
        let source = workspace.join_url(url).ok()?;
        Some(Self {
            workspace,
            source,
            text,
            offset,
        })
    }

    fn key(&self) -> Option<(String, Range<usize>)> {
        let config = self.workspace.config();
        key_at(
            &self.text,
            self.offset,
            config.as_ref().map(|c| c.prefix()),
            lint::addon_name(&self.source),
        )
    }
}

/// The text of the string under the cursor, in every language it has.
pub async fn hover(url: &Url, position: Position) -> Option<Hover> {
    let request = Request::new(url, position).await?;
    let (id, range) = request.key()?;
    let tables = project_tables(&request.workspace);
    let value = if let Some((table, entry)) = find_entry(&tables, &id) {
        markdown(&entry.id, table.path.as_str(), &entry.translations)
    } else {
        with_game(&request.workspace, move |game| {
            let key = game.get(&id)?;
            Some(markdown(
                &key.id,
                game.source(&id).unwrap_or("Arma 3"),
                &game_translations(&key.text),
            ))
        })
        .await??
    };
    Some(Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value,
        }),
        range: Some(text::range_at(&request.text, &range)),
    })
}

/// Jump from a string to its key in the project's `stringtable.xml`.
pub async fn goto_definition(url: &Url, position: Position) -> Option<GotoDefinitionResponse> {
    let request = Request::new(url, position).await?;
    let (id, _) = request.key()?;
    let tables = project_tables(&request.workspace);
    let (table, entry) = find_entry(&tables, &id)?;
    Some(GotoDefinitionResponse::Scalar(Location {
        uri: request.workspace.to_url(&table.path),
        range: entry.range,
    }))
}

/// The translations of one of the game's strings, English first.
fn game_translations<'a>(text: impl IntoIterator<Item = (&'a String, &'a String)>) -> Translations {
    let mut translations: Translations = text
        .into_iter()
        .map(|(language, text)| (language.clone(), unescape(text)))
        .collect();
    translations.sort_by_key(|(language, _)| match language.as_str() {
        "Original" => 0,
        "English" => 1,
        _ => 2,
    });
    translations
}

fn markdown(id: &str, source: &str, translations: &Translations) -> String {
    let mut value = format!("**{id}**\n\n`{source}`\n\n```text\n");
    for (language, text) in translations {
        writeln!(value, "{language}: {text}").expect("writing to a string");
    }
    value.push_str("```");
    value
}

fn completion_item(
    label: &str,
    id: &str,
    source: &str,
    translations: &Translations,
) -> CompletionItem {
    CompletionItem {
        label: label.to_string(),
        kind: Some(CompletionItemKind::TEXT),
        detail: translations.first().map(|(_, text)| text.clone()),
        documentation: Some(Documentation::MarkupContent(MarkupContent {
            kind: MarkupKind::Markdown,
            value: markdown(id, source, translations),
        })),
        ..Default::default()
    }
}

/// The start of a key at the end of `line`, in a string or after a `$`.
fn typed_key(line: &str) -> Option<&str> {
    let word = trailing_word(line);
    let before = &line[..line.len() - word.len()];
    (is_key(word) && before.ends_with(['"', '\'', '$'])).then_some(word)
}

/// Keys that start with what is typed at the end of `line`, the project's
/// own and then the game's. `None` when no key is being typed.
pub async fn key_completions(
    workspace: &EditorWorkspace,
    line: &str,
    position: Position,
) -> Option<CompletionResponse> {
    let typed = typed_key(line)?.to_string();
    let tables = project_tables(workspace);
    let mut items: Vec<_> = tables
        .iter()
        .flat_map(|table| table.entries.iter().map(move |entry| (table, entry)))
        .filter(|(_, entry)| starts_with(&entry.id, &typed))
        .map(|(table, entry)| {
            completion_item(
                &entry.id,
                &entry.id,
                table.path.as_str(),
                &entry.translations,
            )
        })
        .collect();
    items.sort_by(|a, b| a.label.cmp(&b.label));
    // don't read the game's strings for a key that can only be the project's
    let is_own = workspace
        .config()
        .is_some_and(|c| starts_with(&typed, &format!("str_{}_", c.prefix())));
    if !is_own && items.len() <= MAX_COMPLETIONS {
        let typed = typed.clone();
        items.extend(
            with_game(workspace, move |game| game_completions(game, &typed))
                .await
                .unwrap_or_default(),
        );
    }
    if items.is_empty() {
        return None;
    }
    let is_incomplete = items.len() > MAX_COMPLETIONS;
    items.truncate(MAX_COMPLETIONS);
    let start = Position::new(
        position.line,
        position.character.saturating_sub(text::to_u32(typed.len())),
    );
    for (index, item) in items.iter_mut().enumerate() {
        item.sort_text = Some(format!("{index:04}"));
        item.text_edit = Some(CompletionTextEdit::Edit(TextEdit {
            range: LspRange::new(start, position),
            new_text: item.label.clone(),
        }));
    }
    Some(CompletionResponse::List(CompletionList {
        is_incomplete,
        items,
    }))
}

/// One more than can be suggested, to know that there are more.
fn game_completions(game: &Stringtables, typed: &str) -> Vec<CompletionItem> {
    let mut keys: Vec<_> = game
        .iter()
        .filter(|key| starts_with(&key.id, typed))
        .collect();
    keys.sort_by(|a, b| a.id.cmp(&b.id));
    keys.into_iter()
        .take(MAX_COMPLETIONS + 1)
        .map(|key| {
            completion_item(
                &key.id,
                &key.id,
                game.source(&key.id).unwrap_or("Arma 3"),
                &game_translations(&key.text),
            )
        })
        .collect()
}

/// The names of the strings of `addon`, as given to the `LSTRING` macros.
pub fn name_completions(workspace: &EditorWorkspace, addon: &str) -> Vec<CompletionItem> {
    let Some(config) = workspace.config() else {
        return Vec::new();
    };
    let prefix = macro_prefix(config.prefix(), addon);
    let mut items: Vec<_> = project_tables(workspace)
        .iter()
        .flat_map(|table| {
            table
                .entries
                .iter()
                .filter(|entry| starts_with(&entry.id, &prefix))
                .map(|entry| {
                    completion_item(
                        &entry.id[prefix.len()..],
                        &entry.id,
                        table.path.as_str(),
                        &entry.translations,
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect();
    items.sort_by(|a, b| a.label.cmp(&b.label));
    items
}

#[cfg(test)]
mod tests {
    use arma3_wiki::{
        model::{Stringtable, StringtableKey},
        stringtables::Stringtables,
    };
    use tower_lsp::lsp_types::{CompletionResponse, Position};

    use super::{
        find_entry, game_completions, key_at, key_completions, markdown, name_completions,
        project_tables, typed_key,
    };
    use crate::workspace::tests::fixture;

    #[test]
    fn finds_keys() {
        let key = |text: &str, at: &str| {
            let offset = text.find(at).expect("in text");
            key_at(text, offset, Some("fix"), Some("valid"))
                .map(|(id, range)| (id, text[range].to_string()))
        };
        let found = |id: &str, text: &str| Some((id.to_string(), text.to_string()));
        assert_eq!(
            key("hint localize \"STR_A3_x\";", "A3"),
            found("STR_A3_x", "STR_A3_x")
        );
        assert_eq!(
            key("\n a = \"$str_a3_x\";", "str"),
            found("str_a3_x", "str_a3_x")
        );
        assert_eq!(
            key("a = 1;\nhint LLSTRING(Name);", "Name"),
            found("STR_fix_valid_Name", "LLSTRING(Name)")
        );
        assert_eq!(
            key("CSTRING(a); ECSTRING(other, b)", "b)"),
            found("STR_fix_other_b", "ECSTRING(other, b)")
        );
        assert_eq!(key("hint LLSTRING(Name);", "hint"), None);
        assert_eq!(key("SUBCSTRING(Name)", "Name"), None);
        assert_eq!(key("hint \"é\";", "\";"), None);
    }

    #[test]
    fn only_keys_in_strings_are_completed() {
        assert_eq!(typed_key("hint localize \"STR_A"), Some("STR_A"));
        assert_eq!(typed_key("text = \"$str_a3_"), Some("str_a3_"));
        assert_eq!(typed_key("text = $STR_"), Some("STR_"));
        assert_eq!(typed_key("STR_A"), None);
        assert_eq!(typed_key("hint \"ST"), None);
    }

    #[test]
    fn reads_the_project() {
        let workspace = fixture("project");
        let tables = project_tables(&workspace);
        let (table, entry) = find_entry(&tables, "str_FIX_valid_greeting").expect("in the project");
        assert!(table.path.as_str().ends_with("valid/stringtable.xml"));
        assert_eq!(
            (entry.range.start, entry.range.end),
            (Position::new(3, 17), Position::new(3, 39))
        );
        assert_eq!(
            markdown(&entry.id, "x", &entry.translations),
            "**STR_fix_valid_Greeting**\n\n`x`\n\n```text\nEnglish: Hello & welcome\nGerman: Hallo\n```"
        );
        let names: Vec<_> = name_completions(&workspace, "valid")
            .into_iter()
            .map(|item| (item.label, item.detail.unwrap_or_default()))
            .collect();
        assert_eq!(
            names,
            [
                ("Farewell".to_string(), "Goodbye".to_string()),
                ("Greeting".to_string(), "Hello & welcome".to_string())
            ]
        );
        assert_eq!(name_completions(&workspace, "noprefix").len(), 0);
    }

    #[tokio::test]
    async fn completes_the_projects_keys() {
        let line = "hint localize \"STR_fix_valid_g";
        let Some(CompletionResponse::List(list)) =
            key_completions(&fixture("project"), line, Position::new(2, 30)).await
        else {
            panic!("completes a key");
        };
        assert!(!list.is_incomplete);
        let labels: Vec<_> = list.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["STR_fix_valid_Greeting"]);
    }

    #[test]
    fn completes_the_games_keys() {
        let mut game = Stringtables::default();
        game.insert(Stringtable {
            source: "Addons/language_f.pbo".to_string(),
            dlc: None,
            keys: ["STR_A3_b", "STR_A3_a", "STR_3DEN_a"]
                .map(|id| StringtableKey {
                    id: id.to_string(),
                    package: None,
                    container: None,
                    text: [
                        ("Czech".to_string(), "Ahoj".to_string()),
                        ("English".to_string(), "Hi".to_string()),
                    ]
                    .into(),
                })
                .into(),
        });
        let items = game_completions(&game, "str_a3_");
        let labels: Vec<_> = items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["STR_A3_a", "STR_A3_b"]);
        assert_eq!(items[0].detail.as_deref(), Some("Hi"));
    }
}
