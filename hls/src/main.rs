use std::{collections::HashMap, str::FromStr};

use config::ConfigAnalyzer;
use files::FileCache;
use preprocessor::PreprocessorAnalyzer;
use serde_json::Value;
use sqf::SqfAnalyzer;
use tokio::net::TcpStream;
use tower_lsp::jsonrpc::{Error, ErrorCode, Result};
use tower_lsp::{Client, LanguageServer, LspService, Server};

#[allow(clippy::wildcard_imports)]
use tower_lsp::lsp_types::*;

use tracing::{Level, debug, info, warn};

use crate::diag_manager::DiagManager;
use crate::lexer::Language;
use crate::sources::SourceSync;
use crate::workspace::{EditorWorkspace, EditorWorkspaces};

mod audio;
mod call_hierarchy;
mod code_actions;
mod code_lens;
mod color;
mod completion;
mod config;
mod debounce;
mod diag_manager;
mod files;
mod folding;
mod formatting;
mod functions;
mod globals;
mod lexer;
mod links;
mod lint;
mod p3d;
mod paa;
mod path;
mod positions;
mod preprocessor;
mod rpt;
mod selection;
mod sources;
mod sqf;
mod stringtables;
mod symbols;
mod text;
mod workspace;

/// Tokens and expressions are many small allocations, on every thread
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// How long typing must pause before what was typed is checked.
const CHECK_DELAY: std::time::Duration = std::time::Duration::from_millis(400);

#[derive(Clone, clap::Args)]
pub struct Command {
    port: u16,
}

#[derive(Debug)]
struct Backend {
    client: Client,
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(ToString::to_string).collect()
}

#[tower_lsp::async_trait]
impl LanguageServer for Backend {
    async fn initialize(&self, _: InitializeParams) -> Result<InitializeResult> {
        let did_filter = FileOperationRegistrationOptions {
            filters: vec![FileOperationFilter {
                scheme: Some(String::from("file")),
                pattern: FileOperationPattern {
                    glob: "**/*.*".to_string(),
                    matches: Some(FileOperationPatternKind::File),
                    options: None,
                },
            }],
        };
        Ok(InitializeResult {
            server_info: Some(ServerInfo {
                name: "HEMTT Language Server".to_string(),
                version: Some(env!("CARGO_PKG_VERSION").to_string()),
            }),
            capabilities: ServerCapabilities {
                text_document_sync: Some(TextDocumentSyncCapability::Options(
                    TextDocumentSyncOptions {
                        open_close: Some(true),
                        change: Some(TextDocumentSyncKind::INCREMENTAL),
                        save: Some(TextDocumentSyncSaveOptions::SaveOptions(SaveOptions {
                            include_text: Some(true),
                        })),
                        ..TextDocumentSyncOptions::default()
                    },
                )),
                hover_provider: Some(HoverProviderCapability::Simple(true)),
                workspace: Some(WorkspaceServerCapabilities {
                    workspace_folders: Some(WorkspaceFoldersServerCapabilities {
                        supported: Some(true),
                        change_notifications: Some(OneOf::Left(true)),
                    }),
                    file_operations: Some(WorkspaceFileOperationsServerCapabilities {
                        did_create: Some(did_filter.clone()),
                        did_rename: Some(did_filter.clone()),
                        did_delete: Some(did_filter),
                        ..Default::default()
                    }),
                }),
                signature_help_provider: Some(SignatureHelpOptions {
                    // SQF commands are space-separated (`unit setDamage 1`), not
                    // parenthesized calls, so a space must also trigger help
                    trigger_characters: Some(strings(&["(", " "])),
                    retrigger_characters: Some(strings(&[",", ")", " "])),
                    work_done_progress_options: WorkDoneProgressOptions::default(),
                }),
                completion_provider: Some(CompletionOptions {
                    resolve_provider: Some(false),
                    trigger_characters: Some(strings(&["(", ",", "\\", "_", "\""])),
                    ..CompletionOptions::default()
                }),
                call_hierarchy_provider: Some(CallHierarchyServerCapability::Simple(true)),
                code_lens_provider: Some(CodeLensOptions {
                    resolve_provider: Some(true),
                }),
                definition_provider: Some(OneOf::Left(true)),
                references_provider: Some(OneOf::Left(true)),
                document_highlight_provider: Some(OneOf::Left(true)),
                rename_provider: Some(OneOf::Right(RenameOptions {
                    prepare_provider: Some(true),
                    work_done_progress_options: WorkDoneProgressOptions::default(),
                })),
                document_symbol_provider: Some(OneOf::Left(true)),
                workspace_symbol_provider: Some(OneOf::Left(true)),
                document_link_provider: Some(DocumentLinkOptions {
                    resolve_provider: Some(false),
                    work_done_progress_options: WorkDoneProgressOptions::default(),
                }),
                inlay_hint_provider: Some(OneOf::Left(true)),
                folding_range_provider: Some(FoldingRangeProviderCapability::Simple(true)),
                document_formatting_provider: Some(OneOf::Left(true)),
                selection_range_provider: Some(SelectionRangeProviderCapability::Simple(true)),
                code_action_provider: Some(CodeActionProviderCapability::Options(
                    CodeActionOptions {
                        code_action_kinds: Some(vec![CodeActionKind::QUICKFIX]),
                        ..CodeActionOptions::default()
                    },
                )),
                color_provider: Some(ColorProviderCapability::Options(
                    StaticTextDocumentColorProviderOptions {
                        document_selector: Some(vec![
                            DocumentFilter {
                                language: Some("sqf".to_string()),
                                scheme: Some("file".to_string()),
                                pattern: None,
                            },
                            DocumentFilter {
                                language: Some("arma-config".to_string()),
                                scheme: Some("file".to_string()),
                                pattern: None,
                            },
                        ]),
                        id: None,
                    },
                )),
                ..ServerCapabilities::default()
            },
            // positions are UTF-16 code units, the LSP default
            offset_encoding: None,
        })
    }

    async fn initialized(&self, _: InitializedParams) {
        info!("initializing");
        DiagManager::init(self.client.clone());
        match self.client.workspace_folders().await {
            Ok(Some(folders)) => EditorWorkspaces::get().initialize(folders),
            Ok(None) => debug!("no workspace folders"),
            Err(e) => warn!("failed to get workspace folders: {e}"),
        }
        EditorWorkspaces::get().mark_initialized();
        info!("initialized");
    }

    async fn shutdown(&self) -> Result<()> {
        Ok(())
    }

    async fn did_change_workspace_folders(&self, params: DidChangeWorkspaceFoldersParams) {
        debug!("did_change_workspace_folders: {:?}", params);
        EditorWorkspaces::get().changed(params);
    }

    async fn did_create_files(&self, params: CreateFilesParams) {
        self.check(params.files.iter().filter_map(|file| parse(&file.uri)))
            .await;
    }

    async fn did_delete_files(&self, params: DeleteFilesParams) {
        let deleted: Vec<Url> = params
            .files
            .iter()
            .filter_map(|file| parse(&file.uri))
            .collect();
        for url in &deleted {
            self.forget(url).await;
        }
        self.check(deleted).await;
    }

    async fn did_rename_files(&self, params: RenameFilesParams) {
        let mut changed = Vec::new();
        for file in params.files {
            if let Some(old) = parse(&file.old_uri) {
                self.forget(&old).await;
                changed.push(old);
            }
            changed.extend(parse(&file.new_uri));
        }
        self.check(changed).await;
    }

    /// Files changed outside the editor, such as by a `git checkout`. Open
    /// files are left alone, the editor reports their content itself.
    async fn did_change_watched_files(&self, params: DidChangeWatchedFilesParams) {
        let mut changed = Vec::new();
        for change in params.changes {
            if FileCache::get().is_open(&change.uri) {
                continue;
            }
            if change.typ == FileChangeType::DELETED {
                self.forget(&change.uri).await;
            }
            changed.push(change.uri);
        }
        self.check(changed).await;
    }

    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        let document = params.text_document;
        FileCache::get().on_change(&TextDocumentItem {
            uri: document.uri.clone(),
            text: TextInformation::Full(&document.text),
            version: Some(document.version),
        });
        SourceSync::get()
            .on_change(&document.uri, &document.text)
            .await;
        // checked straight away, so its preprocessed output is ready for
        // hover and goto definition
        if Language::from_url(&document.uri) == Some(Language::Sqf) {
            for (workspace, opened) in by_workspace([document.uri]).await {
                SqfAnalyzer::get().on_save(workspace, &opened).await;
            }
        }
    }

    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        let document = TextDocumentItem {
            text: TextInformation::Changes(params.content_changes),
            uri: params.text_document.uri,
            version: Some(params.text_document.version),
        };
        FileCache::get().on_change(&document);
        if let Some(text) = FileCache::get().text(&document.uri) {
            SourceSync::get().on_change(&document.uri, &text).await;
        }
        // check what's being typed once the typing pauses
        let url = document.uri;
        debounce::after(url.clone(), CHECK_DELAY, move || async move {
            match Language::from_url(&url) {
                Some(Language::Sqf) => SqfAnalyzer::get().on_edit(url).await,
                Some(Language::Config) => {
                    for (workspace, edited) in by_workspace([url]).await {
                        ConfigAnalyzer::get().on_save(workspace, &edited).await;
                    }
                }
                None => {}
            }
        });
    }

    async fn did_save(&self, params: DidSaveTextDocumentParams) {
        if let Some(text) = params.text {
            FileCache::get().on_change(&TextDocumentItem {
                uri: params.text_document.uri.clone(),
                text: TextInformation::Full(&text),
                version: None,
            });
        }
        self.check([params.text_document.uri]).await;
    }

    async fn did_close(&self, params: DidCloseTextDocumentParams) {
        FileCache::get().on_close(&params.text_document.uri);
        SourceSync::get().on_close(&params.text_document.uri);
        PreprocessorAnalyzer::get().on_close(&params.text_document.uri);
    }

    async fn hover(&self, params: HoverParams) -> Result<Option<Hover>> {
        let url = &params.text_document_position_params.text_document.uri;
        let position = params.text_document_position_params.position;
        if let Some(hover) = stringtables::hover(url, position).await {
            return Ok(Some(hover));
        }
        if let Some(hover) = ConfigAnalyzer::get().hover(url, position).await {
            return Ok(Some(hover));
        }
        // a function's own documentation says more than the `FUNC` macro
        // that names it
        if let Some(hover) = SqfAnalyzer::get().hover(url, position).await {
            return Ok(Some(hover));
        }
        Ok(PreprocessorAnalyzer::get().hover(url, position).await)
    }

    async fn signature_help(&self, params: SignatureHelpParams) -> Result<Option<SignatureHelp>> {
        if let Some(help) = PreprocessorAnalyzer::get().signature_help(&params).await {
            return Ok(Some(help));
        }
        Ok(SqfAnalyzer::get().signature_help(&params).await)
    }

    async fn goto_definition(
        &self,
        params: GotoDefinitionParams,
    ) -> Result<Option<GotoDefinitionResponse>> {
        let url = &params.text_document_position_params.text_document.uri;
        let position = params.text_document_position_params.position;
        if let Some(def) = stringtables::goto_definition(url, position).await {
            return Ok(Some(def));
        }
        if let Some(def) = SqfAnalyzer::get().goto_definition(url, position).await {
            return Ok(Some(def));
        }
        Ok(PreprocessorAnalyzer::get().goto_definition(&params).await)
    }

    async fn references(&self, params: ReferenceParams) -> Result<Option<Vec<Location>>> {
        let url = &params.text_document_position.text_document.uri;
        let position = params.text_document_position.position;
        let include_declaration = params.context.include_declaration;
        if let Some(locals) = sqf::rename::references(url, position, include_declaration) {
            return Ok(Some(locals));
        }
        Ok(globals::references_at(url, position, include_declaration).await)
    }

    async fn prepare_call_hierarchy(
        &self,
        params: CallHierarchyPrepareParams,
    ) -> Result<Option<Vec<CallHierarchyItem>>> {
        let params = params.text_document_position_params;
        Ok(call_hierarchy::prepare(&params.text_document.uri, params.position).await)
    }

    async fn incoming_calls(
        &self,
        params: CallHierarchyIncomingCallsParams,
    ) -> Result<Option<Vec<CallHierarchyIncomingCall>>> {
        Ok(call_hierarchy::incoming(&params.item))
    }

    async fn outgoing_calls(
        &self,
        params: CallHierarchyOutgoingCallsParams,
    ) -> Result<Option<Vec<CallHierarchyOutgoingCall>>> {
        Ok(call_hierarchy::outgoing(&params.item))
    }

    async fn code_lens(&self, params: CodeLensParams) -> Result<Option<Vec<CodeLens>>> {
        Ok(code_lens::code_lenses(&params.text_document.uri).await)
    }

    async fn code_lens_resolve(&self, lens: CodeLens) -> Result<CodeLens> {
        Ok(code_lens::resolve(lens))
    }

    async fn document_highlight(
        &self,
        params: DocumentHighlightParams,
    ) -> Result<Option<Vec<DocumentHighlight>>> {
        let url = &params.text_document_position_params.text_document.uri;
        let position = params.text_document_position_params.position;
        if let Some(locals) = sqf::rename::document_highlight(url, position) {
            return Ok(Some(locals));
        }
        Ok(globals::highlight_at(url, position).await)
    }

    async fn prepare_rename(
        &self,
        params: TextDocumentPositionParams,
    ) -> Result<Option<PrepareRenameResponse>> {
        sqf::rename::prepare_rename(&params.text_document.uri, params.position)
    }

    async fn rename(&self, params: RenameParams) -> Result<Option<WorkspaceEdit>> {
        sqf::rename::rename(
            &params.text_document_position.text_document.uri,
            params.text_document_position.position,
            &params.new_name,
        )
    }

    async fn document_symbol(
        &self,
        params: DocumentSymbolParams,
    ) -> Result<Option<DocumentSymbolResponse>> {
        Ok(
            symbols::document_symbols(&params.text_document.uri)
                .map(DocumentSymbolResponse::Nested),
        )
    }

    async fn symbol(
        &self,
        params: WorkspaceSymbolParams,
    ) -> Result<Option<Vec<SymbolInformation>>> {
        let workspaces = EditorWorkspaces::get().all();
        Ok(Some(functions::workspace_symbols(
            &workspaces,
            &params.query,
        )))
    }

    async fn document_link(&self, params: DocumentLinkParams) -> Result<Option<Vec<DocumentLink>>> {
        Ok(links::document_links(&params.text_document.uri).await)
    }

    async fn inlay_hint(&self, params: InlayHintParams) -> Result<Option<Vec<InlayHint>>> {
        Ok(SqfAnalyzer::get()
            .inlay_hints(&params.text_document.uri, params.range)
            .await)
    }

    async fn folding_range(&self, params: FoldingRangeParams) -> Result<Option<Vec<FoldingRange>>> {
        Ok(folding::folding_ranges(&params.text_document.uri))
    }

    async fn formatting(&self, params: DocumentFormattingParams) -> Result<Option<Vec<TextEdit>>> {
        formatting::formatting(&params).map_err(|message| Error {
            code: ErrorCode::ServerError(1),
            message: message.into(),
            data: None,
        })
    }

    async fn selection_range(
        &self,
        params: SelectionRangeParams,
    ) -> Result<Option<Vec<SelectionRange>>> {
        Ok(selection::selection_ranges(
            &params.text_document.uri,
            &params.positions,
        ))
    }

    async fn document_color(&self, params: DocumentColorParams) -> Result<Vec<ColorInformation>> {
        Ok(color::info(&params.text_document.uri))
    }

    async fn color_presentation(
        &self,
        params: ColorPresentationParams,
    ) -> Result<Vec<ColorPresentation>> {
        Ok(color::presentation(&params))
    }

    async fn code_action(&self, params: CodeActionParams) -> Result<Option<CodeActionResponse>> {
        Ok(Some(code_actions::code_actions(&params)))
    }

    async fn completion(&self, params: CompletionParams) -> Result<Option<CompletionResponse>> {
        Ok(completion::completion(params.text_document_position).await)
    }
}

impl Backend {
    /// Recheck everything that depends on files that were saved, created,
    /// deleted, or changed on disk. Files that depend on several of them, as
    /// after a `git checkout`, are only checked once.
    #[allow(clippy::unused_self)]
    async fn check(&self, changed: impl IntoIterator<Item = Url> + Send) {
        for (workspace, changed) in by_workspace(changed).await {
            if changed.iter().any(lint::is_project_file) {
                workspace.reload_config();
            }
            ConfigAnalyzer::get()
                .on_save(workspace.clone(), &changed)
                .await;
            SqfAnalyzer::get().on_save(workspace, &changed).await;
        }
    }

    /// Drop what is known about a file that no longer exists.
    #[allow(clippy::unused_self)]
    async fn forget(&self, url: &Url) {
        SqfAnalyzer::get().forget(url).await;
        DiagManager::sync_later();
    }

    async fn processed(&self, params: ProviderParams) -> Result<Option<Value>> {
        let Some(res) = PreprocessorAnalyzer::get().get_processed(params.url).await else {
            return Ok(None);
        };
        match serde_json::to_value(res) {
            Ok(value) => Ok(Some(value)),
            Err(e) => {
                warn!("failed to serialize processed result: {e}");
                Ok(None)
            }
        }
    }
}

/// A file the client reported by URI string.
fn parse(uri: &str) -> Option<Url> {
    Url::from_str(uri)
        .inspect_err(|e| warn!("failed to parse url `{uri}`: {e}"))
        .ok()
}

/// Group files by the workspace they are in, without those in none.
#[allow(
    clippy::mutable_key_type,
    reason = "a workspace is only hashed and compared by its url"
)]
async fn by_workspace(
    urls: impl IntoIterator<Item = Url> + Send,
) -> HashMap<EditorWorkspace, Vec<Url>> {
    let urls: Vec<Url> = urls.into_iter().collect();
    let mut workspaces: HashMap<EditorWorkspace, Vec<Url>> = HashMap::new();
    for url in urls {
        if let Some(workspace) = EditorWorkspaces::get().guess_workspace_retry(&url).await {
            workspaces.entry(workspace).or_default().push(url);
        }
    }
    workspaces
}

#[derive(Debug, serde::Deserialize)]
pub struct ProviderParams {
    url: Url,
}

pub struct TextDocumentItem<'a> {
    uri: Url,
    text: TextInformation<'a>,
    #[allow(dead_code)]
    version: Option<i32>,
}

pub enum TextInformation<'a> {
    Full(&'a str),
    Changes(Vec<TextDocumentContentChangeEvent>),
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(Level::DEBUG)
        .init();

    server().await;
}

async fn server() {
    // second argument is the port
    let Some(port) = std::env::args().nth(1) else {
        eprintln!("usage: hemtt-language-server <port>");
        eprintln!("started by the editor extension, not run directly");
        std::process::exit(2);
    };

    let stream = match TcpStream::connect(format!("127.0.0.1:{port}")).await {
        Ok(stream) => stream,
        Err(e) => {
            eprintln!("failed to connect to 127.0.0.1:{port}: {e}");
            std::process::exit(1);
        }
    };

    info!("connected to server");

    let (read, write) = tokio::io::split(stream);

    let (service, socket) = LspService::build(|client| Backend { client })
        .custom_method("hemtt/audio/convert", Backend::audio_convert)
        .custom_method("hemtt/p3d/json", Backend::p3d_json)
        .custom_method("hemtt/paa/json", Backend::paa_json)
        .custom_method("hemtt/paa/p3d", Backend::paa_p3d)
        .custom_method("hemtt/paa/convert", Backend::paa_convert)
        .custom_method("hemtt/processed", Backend::processed)
        .custom_method("hemtt/path_copy", Backend::path_copy)
        .custom_method("hemtt/sqf/compiled", Backend::sqf_compiled)
        .custom_method("hemtt/rpt/locate", Backend::locate_rpt)
        .finish();
    Server::new(read, write, socket).serve(service).await;
}
