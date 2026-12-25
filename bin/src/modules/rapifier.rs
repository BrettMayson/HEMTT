use std::{
    collections::HashMap,
    sync::{RwLock, atomic::AtomicUsize},
};

use hemtt_common::config::AutoAdd;
use hemtt_config::{
    Config,
    analyze::{analyze_toml, lint_all, lint_check},
    rapify::Rapify,
};
use hemtt_workspace::{
    WorkspacePath,
    addons::{Addon, Location},
};
use rayon::prelude::{IntoParallelRefIterator, ParallelIterator};

use crate::{context::Context, error::Error, progress::progress_bar, report::Report};

use super::Module;

type InnerAddonConfig = RwLock<HashMap<(String, Location), Vec<(WorkspacePath, Config)>>>;

#[derive(Default)]
pub struct AddonConfigs(InnerAddonConfig);

impl std::ops::Deref for AddonConfigs {
    type Target = InnerAddonConfig;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Default)]
pub struct Rapifier;

impl Module for Rapifier {
    fn name(&self) -> &'static str {
        "Rapifier"
    }
    fn priority(&self) -> i32 {
        2000
    }

    fn check(&self, ctx: &Context) -> Result<Report, Error> {
        let mut report = Report::new();
        report.extend(lint_check(
            ctx.config().lints().config().clone(),
            ctx.config().runtime().clone(),
        ));
        Ok(report)
    }

    fn pre_build(&self, ctx: &Context) -> Result<Report, Error> {
        ctx.state().set(AddonConfigs::default());
        let mut report = Report::new();
        let mut entries = Vec::new();
        for addon in ctx.addons() {
            for entry in hemtt_config::files::checkable(ctx.workspace_path(), addon)? {
                entries.push((addon, entry));
            }
        }

        if entries.is_empty() {
            return Ok(report);
        }

        let auto_added_units = AtomicUsize::new(0);
        let auto_added_weapons = AtomicUsize::new(0);

        let held = ctx.workspace_path().hold();
        let progress = progress_bar(entries.len() as u64).with_message("Rapifying Configs");
        let reports = entries
            .par_iter()
            .map(|(addon, entry)| {
                let report = rapify(addon, entry, ctx, &auto_added_units, &auto_added_weapons)?;
                progress.inc(1);
                Ok(report)
            })
            .collect::<Result<Vec<Report>, Error>>()?;

        for new_report in reports {
            report.merge(new_report);
        }

        progress.finish_and_clear();
        info!("Rapified {} addon configs", entries.len());
        let auto_added_units = auto_added_units.load(std::sync::atomic::Ordering::SeqCst);
        if auto_added_units > 0 {
            info!("Auto-added {} units", auto_added_units);
        }
        let auto_added_weapons = auto_added_weapons.load(std::sync::atomic::Ordering::SeqCst);
        if auto_added_weapons > 0 {
            info!("Auto-added {} weapons", auto_added_weapons);
        }
        report.extend(lint_all(Some(ctx.config()), &ctx.addons().to_vec()));
        drop(held);
        Ok(report)
    }
}

pub fn rapify(
    addon: &Addon,
    path: &WorkspacePath,
    ctx: &Context,
    auto_add_units: &AtomicUsize,
    auto_add_weapons: &AtomicUsize,
) -> Result<Report, Error> {
    let mut report = Report::new();
    let processed = match hemtt_preprocessor::Processor::run_with_sources(
        path,
        ctx.config().preprocessor(),
        ctx.sources(),
    ) {
        Ok(processed) => processed,
        Err((_, hemtt_preprocessor::Error::Code(e))) => {
            report.push(e);
            return Ok(report);
        }
        Err((_, e)) => {
            return Err(e.into());
        }
    };
    let checked = hemtt_config::check::check(&processed, Some(ctx.config()));
    for code in checked.codes {
        report.push(code);
    }
    let Some(configreport) = checked.config else {
        return Ok(report);
    };
    report.extend(analyze_toml(
        configreport.config(),
        &path.read_to_string()?,
        path,
        Some(ctx.config()),
        &processed,
    ));
    if report.failed() {
        configreport.push_to_addon(addon);
        return Ok(report);
    }
    if hemtt_config::files::is_model_config(path) {
        configreport.push_to_addon(addon);
        return Ok(report);
    }
    if let Some(rules) = hemtt_config::remote_exec::rules(configreport.config()) {
        let mission = path
            .filename()
            .eq_ignore_ascii_case("description.ext")
            .then(|| path.parent());
        addon
            .build_data()
            .remote_exec()
            .lock()
            .expect("not poisoned")
            .rules
            .push((mission, rules));
    }
    let mut config = configreport.config().clone();
    let out = if std::path::Path::new(&path.filename())
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cpp"))
    {
        if path.filename() == "config.cpp" {
            let (version, cfgpatch) = configreport.required_version();
            let mut file = path;
            let span = cfgpatch.map_or(0..0, |cfgpatch| {
                let map = processed
                    .mapping(cfgpatch.name().span.start)
                    .expect("mapping should exist");
                file = map.original().path();
                map.original().start().0..map.original().end().0
            });
            if ctx.config().rapify().add_units_enabled() {
                let prefixes =
                    auto_add_prefixes(ctx.config().rapify().auto_units(), ctx.config().prefix());
                let prefixes = prefixes.iter().map(String::as_str).collect::<Vec<_>>();
                auto_add_units.fetch_add(
                    config.auto_units(&prefixes),
                    std::sync::atomic::Ordering::SeqCst,
                );
            }
            if ctx.config().rapify().add_weapons_enabled() {
                let prefixes =
                    auto_add_prefixes(ctx.config().rapify().auto_weapons(), ctx.config().prefix());
                let prefixes = prefixes.iter().map(String::as_str).collect::<Vec<_>>();
                auto_add_weapons.fetch_add(
                    config.auto_weapons(&prefixes),
                    std::sync::atomic::Ordering::SeqCst,
                );
            }
            addon
                .build_data()
                .set_required_version(version, file.to_owned(), span);
            ctx.state()
                .get::<AddonConfigs>()
                .write()
                .expect("state is poisoned")
                .entry((addon.name().to_owned(), *addon.location()))
                .or_default()
                .push((file.to_owned(), config.clone()));
        }
        path.with_extension("bin")?
    } else {
        path.to_owned()
    };
    if processed.no_rapify() {
        debug!(
            "skipping rapify for {}, as instructed by preprocessor",
            out.as_str()
        );
        configreport.push_to_addon(addon);
        return Ok(report);
    }
    if &out == path && !report.is_empty() {
        report.keep_source(path.to_owned(), path.read_to_string()?);
    }
    let mut output = match out.create_file() {
        Ok(output) => output,
        Err(e) => {
            return Err(e.into());
        }
    };
    if let Err(e) = config.rapify(&mut output, 0) {
        return Err(e.into());
    }
    configreport.push_to_addon(addon);
    Ok(report)
}

/// The class name prefixes to automatically add to `CfgPatches`
///
/// `true` uses the project's prefix followed by `_`, the usual `TAG_` convention,
/// so a project with prefix `abe` does not pick up its `abex_thing` classes
fn auto_add_prefixes(setting: &AutoAdd, project_prefix: &str) -> Vec<String> {
    match setting {
        AutoAdd::Bool(true) => vec![format!("{project_prefix}_")],
        AutoAdd::Prefixes(prefixes) => prefixes.clone(),
        AutoAdd::Bool(false) => Vec::new(),
    }
}

#[cfg(test)]
mod auto_add_tests {
    use hemtt_common::config::AutoAdd;

    use super::auto_add_prefixes;

    #[test]
    fn project_prefix_is_a_tag() {
        assert_eq!(auto_add_prefixes(&AutoAdd::Bool(true), "abe"), vec!["abe_"]);
        assert_eq!(
            auto_add_prefixes(&AutoAdd::Bool(false), "abe"),
            Vec::<String>::new()
        );
        // explicit prefixes are used as written
        assert_eq!(
            auto_add_prefixes(&AutoAdd::Prefixes(vec![String::from("abe")]), "abe"),
            vec!["abe"]
        );
    }
}
