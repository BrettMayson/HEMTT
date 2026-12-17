# HEMTT

HEMTT is a free, [open source](https://github.com/BrettMayson/HEMTT) build tool for Arma 3 mods. It checks SQF and configs for mistakes, builds and signs PBOs, launches the game for testing, and publishes to the Steam Workshop.

It runs on Windows, Linux, and macOS, and is used by mods such as [ACE3](https://github.com/acemod/ACE3), [CBA_A3](https://github.com/CBATeam/CBA_A3), and [ACRE2](https://github.com/IDI-Systems/acre2).

## Where to start

- **New to Arma 3 modding?** Create [your first mod](getting-started.md)
- **Already have a mod?** [Install HEMTT](installation/index.md), and [add it to your project](getting-started.md#already-have-a-mod)
- **Using VS Code?** Install the [HEMTT extension](vscode.md) to see mistakes while you type
- **Using an AI agent?** Give it [these instructions](ai-agents.md)

## What is HEMTT?

HEMTT is a replacement for tools like [Addon Builder](https://community.bistudio.com/wiki/Addon_Builder) and [pboProject](https://community.bistudio.com/wiki/pboProject).

HEMTT supports the majority of the features found in Bohemia's tools, but prioritizes support for the workflows of best practices and modern modding.

HEMTT is slightly opinionated, most configurations are supported, but some niche features are not and will not be supported. This is to keep the codebase small and maintainable, as well as promote best practices.

## Recommended Workflow

HEMTT works best when used in a Git based project, but the HEMTT executable should not be added to your version control.

We recommend VS Code with the official [HEMTT extension](vscode.md). It shows errors while you type, and adds completion, navigation, and viewers for Arma files.

Using HEMTT in VS Code's integrated terminal is the recommended way to use HEMTT, the output can have helpful information that may be missed otherwise.
