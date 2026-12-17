//! `hemtt publish`: build a release and upload it to the Steam Workshop
//!
//! [`update::prepare`] validates the metadata and builds the release,
//! [`workflow::publish`] sequences the Steam operations,
//! and [`native`] makes the Steamworks SDK calls.

use std::io::IsTerminal;

use steamworks::PublishedFileId;

use crate::{
    Error,
    commands::{build::BuildArgs, release::ReleaseArgs},
    report::Report,
};

mod create;
#[deny(clippy::undocumented_unsafe_blocks)]
mod native;
mod preflight;
mod text;
mod update;
mod workflow;

#[cfg(test)]
mod tests;

/// Arma 3's Steam app ID
const APP_ID: steamworks::AppId = steamworks::AppId(107_410);

#[derive(clap::Parser)]
#[command(verbatim_doc_comment)]
/// Publish addon to Steam Workshop
///
/// `hemtt publish` will upload your mod to the Steam Workshop.
/// It builds your project using [`hemtt release`](./release.md) and uploads the build to the Steam Workshop, handling both initial creation and updates of existing items.
///
/// ## Getting Started
///
/// When you run `hemtt publish`, if you don't have a published item ID,
/// you will be prompted to create a new Steam Workshop item.
/// This will generate a `meta.cpp` file in the current directory with your published item ID.
/// Subsequent runs will update the existing item without prompting.
///
/// Use `--new` to create the item without being asked, see [New Items](#new-items).
///
/// The release is finished after the item is created, so the new ID is included in the uploaded `meta.cpp` and in the release archives.
///
/// Steam must be running and logged in.
///
/// ### Workshop legal agreement
///
/// Steam keeps an item hidden until its owner has accepted the [Steam Workshop legal agreement](https://steamcommunity.com/sharedfiles/workshoplegalagreement).
/// If it has not been accepted, HEMTT warns when creating the item, and the publish fails after the upload:
/// the content is on the Workshop, but the item stays hidden and Required Items are not updated.
/// Accept the agreement, then run `hemtt publish` again.
///
/// ## meta.cpp
///
/// The `meta.cpp` file stores your Steam Workshop published item ID.
/// It must be located in the root of your project (where you run `hemtt publish`).
///
/// ```cpp
/// protocol = 1;
/// publishedid = 1234567890;
/// ```
///
/// ### Storing the ID
///
/// When you run `hemtt publish` and create a new item, HEMTT will automatically create or update your `meta.cpp` file with the `publishedid`.
/// This file should be committed to version control so the team can publish updates.
///
/// To manually set the published ID, add it to your `meta.cpp`:
/// ```cpp
/// protocol = 1;
/// publishedid = YOUR_WORKSHOP_ID_HERE;
/// ```
///
/// You can find your Workshop item ID in the URL on the Steam Community Hub: `https://steamcommunity.com/sharedfiles/filedetails/?id=YOUR_WORKSHOP_ID_HERE`
///
/// ## Workshop Configuration
///
/// Configure publishing in `.hemtt/publish.toml`,
/// or in `[hemtt.publish]` in `.hemtt/project.toml`.
/// Use one source only: if `publish.toml` exists, setting anything in `[hemtt.publish]` is an error.
/// Unknown keys are an error in both, so a misspelled setting fails instead of being ignored.
/// Paths in either source are relative to the project root.
/// The separate file has no table header:
///
/// ```toml
/// title = "Example Mod"
/// language = "english"
/// visibility = "private"
/// tags = ["Mod", "Weapon", "Editor Extension"]
/// description = "DESCRIPTION.md"
/// changelog = "CHANGELOG.md"
/// preview = "preview.png"
/// required_items = ["450814997", "463939057"]
/// additional_previews = [
///     { type = "image", path = "gallery/screenshot.png" },
///     { type = "image", path = "gallery/screenshot.jpg" },
///     { type = "image", path = "gallery/animation.gif" },
///     { type = "youtube", video_id = "dQw4w9WgXcQ" },
/// ]
/// ```
///
/// All settings are optional.
/// On updates, omitted settings preserve the corresponding Workshop metadata.
/// On creation, the title defaults to the project name and tags default to `["Mod"]`.
/// Configured titles and tags also apply to subsequent updates.
///
/// - `title`: the Workshop item title, at most 128 UTF-8 bytes.
/// - `language`: the [Steam API language code](https://partner.steamgames.com/doc/store/localization/languages) that the title and description are written in.
///   Steam defaults to `english`.
///   One of `arabic`, `brazilian`, `bulgarian`, `czech`, `danish`, `dutch`, `english`, `finnish`, `french`, `german`, `greek`, `hungarian`, `indonesian`, `italian`, `japanese`, `koreana`, `latam`, `malay`, `norwegian`, `polish`, `portuguese`, `romanian`, `russian`, `schinese`, `spanish`, `swedish`, `tchinese`, `thai`, `turkish`, `ukrainian`, or `vietnamese`.
/// - `visibility`: `public`, `friends_only`, `private`, or `unlisted`.
/// - `tags`: the exact Steam tag names, see [Tags](#tags).
///   Each tag must be 1 to 255 printable ASCII characters, without commas.
///   Duplicate tags are removed, keeping the first occurrence.
/// - `description`: a UTF-8 file with the Workshop description.
///   Files ending in `.md` or `.markdown` are converted from Markdown to Steam `BBCode`.
///   Any other file, such as `DESCRIPTION.txt`, is uploaded as-is, so write it in Steam `BBCode`.
///   The uploaded text must be shorter than 8,000 bytes.
/// - `changelog`: a UTF-8 file following [Keep a Changelog](https://keepachangelog.com/en/1.0.0/).
///   The current project version must have an entry.
///   Its notes, under a `Version <version>` heading, become the Steam Change Note, which must be shorter than 8,000 bytes.
///   When omitted, HEMTT submits `Version <version>`.
/// - `preview`: a local primary Workshop picture.
/// - `required_items`: Workshop item IDs as nonzero decimal strings, such as `CBA_A3` and ACE3 in the example.
///   These are Workshop dependencies, not DLC IDs.
///   Duplicate IDs are removed, and the item cannot require itself.
/// - `additional_previews`: the ordered gallery, separate from `preview`.
///   Images use `type = "image"` and `path`; `YouTube` videos use `type = "youtube"` and the existing video's 11-character `video_id`.
///   Local video upload is not supported.
///   Unlike tags and Required Items, a duplicate image path or video ID is an error.
///
/// ### Replacement lists
///
/// Configured `tags`, `required_items`, and `additional_previews` are complete replacement lists.
/// Omit a list to preserve it; set `[]` to clear it.
///
/// When `additional_previews` is configured, every publish removes **all** additional previews on the item,
/// including any added by hand on the Workshop page, and adds the configured list in order.
/// Every listed image is uploaded again each time, so changed images are picked up.
/// To manage the gallery on the Workshop page instead, leave `additional_previews` out.
///
/// ### Automatic Arma metadata
///
/// When creating an item, HEMTT also sets the `bis_platform` and `bis_displayName` key-value tags that Arma 3 reads.
/// `bis_displayName` is always the project `name`, even when `title` is configured.
/// These are only set on creation, and are not changed by later updates.
///
/// ### Validation
///
/// Before building or connecting to Steam, HEMTT checks all local metadata sources and reports validation errors together.
/// Primary and additional images must be readable, nonempty PNG, JPEG, or GIF files strictly smaller than 1,000,000 bytes,
/// with a matching filename extension.
/// HEMTT decodes images locally, including every GIF frame, and rejects invalid files without resizing or converting them.
/// HEMTT cannot check tag names, `YouTube` video availability, or whether Required Items exist; these need a real publish to test.
///
/// The upload and Required Items updates are separate Steam operations.
/// HEMTT waits for their results and reports failures, including dependency failures after a successful content upload.
/// Such an error does not roll back the upload.
/// HEMTT waits up to 1 hour for the upload, and 60 seconds for every other Steam operation.
/// After a timeout, Steam may still finish the operation, so check the item before publishing again.
///
/// ### Tags
///
/// Steam silently ignores tags it does not know, so a misspelled tag is dropped without an error.
/// HEMTT checks tag syntax only, so use these exact names.
/// The categories are for reference; `tags` is one flat list.
///
/// | Category | Tags |
/// |---|---|
/// | Item type | `Mod`, `Campaign` |
/// | Mod type | `Animation`, `Boat`, `Character`, `Editor Extension`, `Equipment`, `Helicopter`, `Mechanics`, `Plane`, `Sound`, `Structure`, `Terrain`, `Tracked`, `Weapon`, `Wheeled` |
/// | Mod target | `Server` |
/// | Scenario gameplay | `Singleplayer`, `Multiplayer`, `Coop`, `Persistent`, `PvP`, `FiringDrill`, `TimeTrial`, `Zeus` |
/// | Scenario type | `Air`, `Infantry`, `Vehicles`, `Water` |
/// | Scenario map | `Altis`, `Malden 2035`, `Stratis`, `Tanoa`, `Livonia`, `Weferlingen`, `Weferlingen (Winter)`, `Cam Lao Nam`, `Khe Sanh`, `Gabreta`, `Sefrou-Ramal`, `Normandy`, `Mortain`, `VR`, `OtherMap` |
/// | DLC classification | `KartsDLC`, `HelicoptersDLC`, `MarksmenDLC`, `Apex`, `Jets`, `Malden`, `Laws of War`, `Tanks`, `Contact`, `Contact (Platform)`, `Global Mobilization`, `S.O.G. Prairie Fire`, `CSLA Iron Curtain`, `Western Sahara`, `Spearhead 1944`, `Reaction Forces`, `Expeditionary Forces` |
///
/// DLC classification tags only label the item, they are not Required Items.
///
/// ## Build Configuration
///
/// `hemtt publish` uses the same build configuration as [`hemtt release`](./release.md).
/// All signing and archiving options apply to the released build before upload.
///
/// ## Dry Run
///
/// Use `--dry-run` to preview what would be submitted to the Steam Workshop without connecting to Steam or uploading anything.
/// This builds the release and prints the complete metadata, image formats, dimensions, sizes, video IDs, dependencies, Change Note, and content that would be sent.
///
/// ```bash
/// hemtt publish --dry-run
/// ```
///
/// ## Confirmation
///
/// Before connecting to Steam, `hemtt publish` prints the same summary as `--dry-run` and asks to confirm.
/// For a new item, the summary is shown before the item is created, so declining leaves nothing on the Workshop.
///
/// Use `--yes` (`-y`) to publish without asking.
/// HEMTT does not ask when it is not running in an interactive terminal, such as in CI, so `--yes` is not needed there.
///
/// ```bash
/// hemtt publish --yes
/// ```
///
/// ## New Items
///
/// Use `--new` to create a new Workshop item without choosing it from the menu.
/// The new ID is stored in `meta.cpp`, the same as when choosing to create an item.
/// It is an error to use `--new` when `meta.cpp` already exists, so the ID of an existing item is never replaced.
///
/// HEMTT still asks to confirm the publish, add `--yes` to create and publish without any prompts.
///
/// ```bash
/// hemtt publish --new --yes
/// ```
///
pub struct Command {
    #[clap(flatten)]
    pub build: BuildArgs,

    #[clap(flatten)]
    pub release: ReleaseArgs,

    #[arg(long = "dry-run")]
    /// Preview the update that would be submitted to Steam without uploading
    ///
    /// Builds the release and prints all configured metadata, media, dependencies, Change Note, and content that would be sent to the Steam Workshop, without connecting to Steam or modifying the Workshop item.
    pub dry_run: bool,

    #[arg(long = "yes", short = 'y')]
    /// Publish without asking for confirmation
    ///
    /// Not needed when HEMTT is not running in an interactive terminal, such as in CI, as it does not ask there.
    pub yes: bool,

    #[arg(long = "new")]
    /// Create a new Workshop item, without asking whether to create one or use an existing ID
    ///
    /// The new ID is stored in `meta.cpp`. Fails if `meta.cpp` already exists.
    pub new: bool,

    #[clap(flatten)]
    pub global: crate::GlobalArgs,
}

/// Execute the publish command after a complete local preflight.
///
/// # Errors
/// Returns build, configuration, or Steam Workshop errors.
pub fn execute(cmd: &Command) -> Result<Report, Error> {
    let meta_path = std::env::current_dir()?.join("meta.cpp");
    let id = if meta_path.exists() {
        if cmd.new {
            return Err(Error::Workshop(
                "`--new` creates a new Workshop item, but `meta.cpp` already exists. Remove `--new` to update the existing item, or remove `meta.cpp` to create a new one".to_string(),
            ));
        }
        Some(get_id()?)
    } else {
        None
    };
    let (mut report, prepared) = update::prepare(cmd, id)?;
    let Some(mut prepared) = prepared else {
        return Ok(report);
    };
    // A new item's ID must be in the release before it is finished, and creating the item
    // happens after confirming, so only an existing item's release is finished first
    if id.is_some() || cmd.dry_run {
        report.merge(prepared.finish_release(false)?);
        if report.failed() {
            return Ok(report);
        }
    }
    prepared.print();
    if cmd.dry_run {
        info!("Dry run, nothing was submitted to Steam");
        return Ok(report);
    }
    confirm(cmd.yes)?;
    let steam = native::SteamWorkshop::connect()?;
    let (id, create) = if let Some(id) = id {
        (id, false)
    } else {
        let (id, create) = if cmd.new {
            (create_item(&steam)?, true)
        } else {
            prompt_create_item(&steam)?
        };
        report.merge(prepared.finish_release(true)?);
        if report.failed() {
            return Ok(report);
        }
        (id, create)
    };
    workflow::publish(
        &steam,
        id,
        &prepared.content_path,
        &prepared.metadata,
        create,
    )?;
    println!(
        "Updated on Steam Workshop: https://steamcommunity.com/sharedfiles/filedetails/?id={}",
        id.0
    );
    Ok(report)
}

/// Get a nonzero published file ID from meta.cpp.
///
/// # Errors
/// Returns an error for missing, malformed, zero, or overflowing IDs.
///
/// # Panics
/// Panics if the hardcoded regular expression cannot be compiled.
pub fn get_id() -> Result<PublishedFileId, Error> {
    let path = std::env::current_dir()?.join("meta.cpp");
    if !path.exists() {
        return Err(Error::PublishedIdNotFound);
    }
    let content = fs_err::read_to_string(path)?;
    let regex = regex::Regex::new(r"\bpublishedid\s*=\s*(\d+)\s*;").expect("valid meta regex");
    let id = regex
        .captures(&content)
        .and_then(|capture| capture[1].parse::<u64>().ok())
        .filter(|id| *id > 0)
        .ok_or(Error::PublishedIdNotFound)?;
    Ok(PublishedFileId(id))
}

/// Ask to go ahead with the publish shown
///
/// Skipped when `yes` was given, or when there is no one to ask:
/// in CI, or when stdin is not an interactive terminal.
///
/// # Errors
/// Returns an error if the publish is declined.
fn confirm(yes: bool) -> Result<(), Error> {
    if yes || crate::is_ci() || !std::io::stdin().is_terminal() {
        return Ok(());
    }
    if dialoguer::Confirm::new()
        .with_prompt("Publish to the Steam Workshop?")
        .default(false)
        .interact()?
    {
        Ok(())
    } else {
        Err(Error::Workshop("Publishing cancelled".to_string()))
    }
}

/// Create a new item, and store its ID in `meta.cpp`
fn create_item(steam: &native::SteamWorkshop) -> Result<PublishedFileId, Error> {
    let id = steam.create_item()?;
    create::store_id(id.0)?;
    info!(
        "Created Workshop item {} and stored its ID in meta.cpp",
        id.0
    );
    Ok(id)
}

/// Ask whether to create a new item or enter an existing ID, and store the ID in `meta.cpp`
///
/// Returns the ID, and whether the item was created here.
fn prompt_create_item(steam: &native::SteamWorkshop) -> Result<(PublishedFileId, bool), Error> {
    match dialoguer::Select::new()
        .with_prompt("Workshop item not found")
        .default(0)
        .items([
            "Create a new Workshop item",
            "Input existing Workshop ID",
            "Cancel",
        ])
        .interact()?
    {
        0 => Ok((create_item(steam)?, true)),
        1 => {
            let id = dialoguer::Input::<u64>::new()
                .with_prompt("Enter existing Workshop ID")
                .validate_with(|value: &u64| {
                    if *value > 0 {
                        Ok(())
                    } else {
                        Err("Workshop ID must be nonzero")
                    }
                })
                .interact()?;
            create::store_id(id)?;
            Ok((PublishedFileId(id), false))
        }
        _ => Err(Error::Workshop("Publishing cancelled".to_string())),
    }
}

/// Run `f` with stdout and stderr captured, hiding the Steam SDK's console output
fn silence_steam_output<F, R>(f: F) -> R
where
    F: FnOnce() -> R,
{
    let capture = hemtt_common::capture::OutputCapture::new();
    let result = f();
    capture.finish();
    result
}
