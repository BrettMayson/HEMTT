# AI Agents

HEMTT works well with AI coding agents, such as Claude Code, Codex, Cursor, and GitHub Copilot. Agents often make mistakes in SQF, like using commands that don't exist or passing the wrong types. `hemtt check` finds many of these in seconds, without starting the game, so the agent can fix them by itself.

## Instructions for your agent

Copy this into the file your agent reads in your project, such as `AGENTS.md` or `CLAUDE.md`:

```markdown
This is an Arma 3 mod, built with HEMTT (https://hemtt.dev).

- Run `hemtt check` after every change to a config, script, or stringtable. It exits with an error if there are problems. Fix them all before finishing.
- Run `hemtt explain <code>` to learn about a lint, for example `hemtt explain L-S05`.
- Each folder in `addons` is built into one PBO. Its `$PBOPREFIX$` file sets its path in the game.
- Settings are in `.hemtt/project.toml`. Documentation: https://hemtt.dev/llms.txt
- Do not edit `.hemttout` or `releases`, HEMTT creates them.
- Do not turn off lints, create signing keys, or run `hemtt publish` unless asked to.
```

## Commands for agents

| Command | Use |
|---|---|
| [`hemtt check`](commands/check.md) | Find errors in the whole project. The fastest way to verify a change |
| [`hemtt check --pedantic`](commands/check.md) | Also run the lints that are off by default |
| [`hemtt explain <lint>`](commands/explain.md) | What a lint means, with examples of wrong and right code |
| [`hemtt build`](commands/build.md) | Build PBOs for testing |
| [`hemtt release`](commands/release.md) | Build, sign, and zip the mod |
| [`hemtt value <name>`](commands/value.md) | Read a project setting, such as `project.version` |

Commands exit with a code other than `0` when they fail. Use `--no-color` for plain text output.

`hemtt check` can't tell if the mod does what you want in the game. Test that yourself with [`hemtt launch`](commands/launch.md), or write tests for [`hemtt test`](commands/test.md), which needs Arma 3 to be installed.

## Creating a project without prompts

`hemtt new` asks questions, so it needs an interactive terminal. An agent can create these files instead, replacing `abe` with the prefix of the mod:

```toml,fp=.hemtt/project.toml
name = "Advanced Banana Environment"
author = "ABE Team"
prefix = "abe"
mainprefix = "z"

[version]
major = 0
minor = 1
patch = 0
git_hash = 0
```

```text,fp=addons/main/$PBOPREFIX$
z\abe\addons\main
```

```cpp,fp=addons/main/config.cpp
class CfgPatches {
    class abe_main {
        name = "Advanced Banana Environment - Main";
        author = "ABE Team";
        units[] = {};
        weapons[] = {};
        requiredVersion = 2.20;
        requiredAddons[] = {"A3_Data_F"};
    };
};
```

```gitignore,fp=.gitignore
*.pbo
.hemttout
releases
*.biprivatekey
*.hemttprivatekey
```

Then run `git init` and `hemtt check`. [Your First Mod](getting-started.md) shows how to add a function.
