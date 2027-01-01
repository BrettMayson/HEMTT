# HEMTT for Arma 3

Write Arma 3 mods in VS Code, with SQF and config support that understands your whole project.

This is the official extension of [HEMTT](https://hemtt.dev), the open source build tool for Arma 3 mods. It finds the same problems as `hemtt check`, while you type.

## Features

### Find mistakes before you start the game

- Errors and lints for SQF and configs as you type, with the same checks as `hemtt check`
- Quick fixes for lints that have a suggestion
- Macros and includes are resolved like in the game, so code using CBA style macros is checked correctly

### Write SQF faster

- Completion for SQF commands, your project's functions, and macros
- Documentation from the Arma 3 wiki when hovering over commands and BIS functions, and the header comment for your own functions
- Signature help for commands and macros
- Parameter names in front of the arguments of calls to your functions, BIS functions, and the functions of CBA, ACE3 and others
- Format SQF and configs, with the same rules as `hemtt format`
- Syntax highlighting for SQF, configs, and other Arma file types

### Find your way around a project

- Go to the definition of functions, macros, and private variables
- Find every use of a function or global variable across the project, in any form: `FUNC`, `EFUNC`, `GVAR`, `QGVAR`, or the full name
- See what calls a function, and what it calls, with the call hierarchy
- See how often a function is used, above its file and its `PREP`
- Rename private variables
- Search for functions, and see an outline of config classes, functions, and macros
- Clickable links for includes and paths

### Work with Arma files

- View `.paa` textures, `.p3d` models, and `.wss` sounds in the editor
- Convert images to and from PAA, and audio to and from WSS
- See a file after preprocessing, or the compiled SQF
- Copy the in-game path of a file
- Open the last Arma 3 RPT log

## Getting started

1. Install this extension.
2. Open the root folder of your mod, the one that contains `.hemtt/project.toml`.

That's it, the extension downloads the language server by itself. It is available for Windows (x64), Linux (x64), and macOS (Apple Silicon).

New to Arma 3 modding, or not using HEMTT yet? Follow [Your First Mod](https://hemtt.dev/getting-started.html).

To build, test, and release your mod, [install HEMTT](https://hemtt.dev/installation/index.html) as well.

## Help

- [Documentation](https://hemtt.dev)
- [Report a problem](https://github.com/BrettMayson/HEMTT/issues)
- `#hemtt` on the [ACE3 Discord](https://acemod.org/discord)

## Credit

The language specs are based on the [SQF Language](https://github.com/Armitxes/VSCode_SQF) VSCode extension by [Armitxes](https://github.com/Armitxes).
