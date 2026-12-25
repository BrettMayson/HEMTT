use crate::{
    context::{self, Context},
    error::Error,
    executor::Executor,
    modules::{
        Binarize, Files, Rapifier, meta::Meta, paa::Paa, pbo::Collapse, summary::Summary,
        tex_headers::TexHeaders,
    },
    report::Report,
};

use super::global_modules;

#[derive(clap::Parser)]
#[command(verbatim_doc_comment)]
/// Build the project for final testing
///
/// `hemtt build` will build your mod into `.hemttout/build`.
/// It will binarize all applicable files, and will not
/// create folder links like [`hemtt dev`](./dev.md).
///
/// It is intended to be used for testing your mod locally before release.
///
/// ## Binarization
///
/// By default, supported file types are converted to
/// their binary formats for optimal game performance. This process is slower but
/// produces smaller, faster-loading files similar to BI's official addons.
///
/// ## Configuration
///
/// ```toml,fp=.hemtt/project.toml
/// [hemtt.build]
/// optional_mod_folders = false # Default: true
/// ```
///
/// ### `optional_mod_folders`
///
/// By default, `hemtt build` will create separate mods for each optional mod folder.
///
/// ### PAA Conversion
///
/// `hemtt build` will convert supported image files to the PAA format.
///
/// The conversion can be configured in the project configuration under `[hemtt.paa]`.
///
/// ```toml,fp=.hemtt/project.toml
/// [hemtt.paa]
/// enabled = false # Default: true
/// extensions = [] # Always uses ["png", "tga"], additional extensions can be added here
/// allow_argb8 = "ask" # Default: "ask", can also be "allow" or "deny"
/// ```
///
/// ### `enabled`
///
/// Determines if PAA conversion is enabled.
///
/// #### `extensions`
///
/// Specifies the image file extensions that should be converted to PAA format.
///
/// #### `allow_argb8`
///
/// Determines if ARGB8 images are allowed during PAA conversion. This format is only used for non-standard images that aren't using powers of two textures.
///
/// - `"ask"`: Prompt the user for each ARGB8 image.
/// - `"allow"`: Allow all ARGB8 images.
/// - `"deny"`: Deny all ARGB8 images.
pub struct Command {
    #[clap(flatten)]
    build: BuildArgs,

    #[clap(flatten)]
    just: super::JustArgs,

    #[clap(flatten)]
    global: crate::GlobalArgs,
}

#[derive(clap::Args)]
#[allow(clippy::module_name_repetitions)]
pub struct BuildArgs {
    #[arg(long, action = clap::ArgAction::SetTrue)]
    /// Do not binarize the project
    ///
    /// Files will be copied directly into the PBO without binarization. `config.cpp`, `*.rvmat`, `*.ext`, `*.sqm`,
    /// `*.bikb`, `*.bisurf` will still be rapified.
    /// This can be configured per addon in [`addon.toml`](../configuration/addon#binarize).
    ///
    /// Useful for faster builds during testing when you don't need optimized file formats.
    no_bin: bool,
    #[arg(long, action = clap::ArgAction::SetTrue)]
    /// Do not rapify (cpp, rvmat, ext, sqm, bikb, bisurf)
    ///
    /// They will be copied directly into the PBO.
    /// This can be configured per addon in [`addon.toml`](../configuration/addon#rapify).
    no_rap: bool,

    #[clap(flatten)]
    macros: super::MacroArgs,
}

/// Execute the build command, build a new executor
///
/// # Errors
/// [`Error`] depending on the modules
pub fn execute(cmd: &Command) -> Result<Report, Error> {
    let just = cmd
        .just
        .just
        .iter()
        .map(|s| s.to_lowercase())
        .collect::<Vec<_>>();
    let mut ctx = Context::new(
        Some("build"),
        if just.is_empty() {
            context::PreservePrevious::Remove
        } else {
            warn!("keeping previous build artifacts");
            context::PreservePrevious::Keep
        },
        true,
    )?;
    if !just.is_empty() {
        super::check_just(&ctx, &just)?;
        ctx = ctx.filter(|a, _| just.contains(&a.name().to_lowercase()));
        let runtime = ctx.config().runtime().clone().with_just(true);
        let config = ctx.config().clone().with_runtime(runtime);
        ctx = ctx.with_config(config);
    }
    let mut executor = executor(ctx, &cmd.build);

    if !just.is_empty() {
        warn!("Use of `--just` is not recommended, only use it if you know what you're doing");
    }

    info!("Creating `build` version");

    executor.run()
}

#[must_use]
pub fn executor(ctx: Context, args: &BuildArgs) -> Executor {
    let mut executor = Executor::new(args.macros.apply(ctx));
    global_modules(&mut executor);

    executor.collapse(Collapse::No);

    if !args.no_rap {
        executor.add_module(Box::<Rapifier>::default());
    }
    if !args.no_bin {
        executor.add_module(Box::<Binarize>::default());
    }
    executor.add_module(Box::<TexHeaders>::default());
    executor.add_module(Box::<Files>::default());
    executor.add_module(Box::<Summary>::default());
    executor.add_module(Box::<Meta>::default());
    executor.add_module(Box::<Paa>::default());

    executor.init();
    executor.check();
    executor.build(true);

    executor
}
