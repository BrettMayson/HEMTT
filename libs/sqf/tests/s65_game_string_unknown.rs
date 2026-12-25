#![allow(clippy::unwrap_used)]

//! `s65_game_string_unknown` runs on every addon at once, and against the
//! game's strings, which are not always available.

use arma3_wiki::{
    model::{Stringtable, StringtableKey},
    stringtables::Stringtables,
};
use hemtt_sqf::analyze::lints::s65_game_string_unknown::check;
use hemtt_workspace::{
    LayerType,
    addons::Addon,
    position::{LineCol, Position},
    reporting::{Severity, WorkspaceFiles},
};

fn run(game: &Stringtables) -> Vec<String> {
    let workspace = hemtt_workspace::Workspace::builder()
        .physical(
            &std::path::PathBuf::from("tests/game_strings"),
            LayerType::Source,
        )
        .finish(None, false, &hemtt_common::config::PDriveOption::Disallow)
        .unwrap();
    let script = workspace.join("addons/test/script.sqf").unwrap();
    let source = script.read_to_string().unwrap();
    let addon = Addon::test_addon();
    let mut used = Vec::new();
    let mut offset = 0;
    for (index, line) in source.split_inclusive('\n').enumerate() {
        let quote = line.find('"').unwrap();
        let key = line[quote + 1..].split('"').next().unwrap();
        let at = |column: usize| LineCol(offset + column, (index + 1, column + 1));
        used.push((
            key.to_lowercase(),
            Position::new(at(quote), at(quote + 1), script.clone()),
        ));
        offset += line.len();
    }
    addon
        .build_data()
        .localizations()
        .lock()
        .unwrap()
        .extend(used);
    let files = WorkspaceFiles::new();
    check(
        &[addon],
        &["str_3den_ignored".to_string()],
        Severity::Warning,
        || game,
    )
    .iter()
    .map(|code| code.diagnostic().unwrap().to_string(&files))
    .collect()
}

#[test]
fn reports_strings_the_game_does_not_have() {
    let mut game = Stringtables::default();
    game.insert(Stringtable {
        source: "Addons/language_f.pbo".to_string(),
        dlc: None,
        keys: ["STR_A3_Radio_B", "STR_3DEN_Open"]
            .map(|id| StringtableKey {
                id: id.to_string(),
                package: None,
                container: None,
                text: std::collections::BTreeMap::default(),
            })
            .into(),
    });
    insta::assert_snapshot!(run(&game).join("\n").replace('\r', ""));
}

#[test]
fn skipped_without_the_games_strings() {
    assert_eq!(run(&Stringtables::default()).len(), 0);
}
