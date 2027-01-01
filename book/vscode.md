# VS Code Extension

The official HEMTT extension adds support for Arma 3 modding to VS Code. It understands SQF, configs, and macros across your whole project, and finds the same problems as [`hemtt check`](commands/check.md) while you type.

[**Install from the VS Code Marketplace**](https://marketplace.visualstudio.com/items?itemName=BrettMayson.hemtt), or run:

```bash
code --install-extension BrettMayson.hemtt
```

Then open the root folder of your mod, the one that contains `.hemtt/project.toml`.

The extension downloads the HEMTT language server by itself, for Windows (x64), Linux (x64), and macOS (Apple Silicon). To build and launch your mod, [install HEMTT](installation/index.md) as well.

## Features

### Checking

- Errors and [lints](lints/index.md) for SQF and configs, shown as you type. Code that never runs, and variables that are never used, are faded
- Quick fixes for lints that have a suggestion
- Files changed outside of the editor, such as by `git checkout`, are checked again

### Writing

- Completion for SQF commands, your project's functions, and macros
- Documentation from the Arma 3 wiki when hovering over commands and BIS functions
- Function headers and macro definitions on hover
- Signature help for commands and macros
- Parameter names in front of the arguments of calls to your functions, BIS functions, and the functions of CBA, ACE3 and others. Turn them off with the VS Code setting `editor.inlayHints.enabled`
- Format SQF and configs, with the same rules as [`hemtt format`](commands/format.md)
- Syntax highlighting for SQF, configs, and other Arma file types

### Navigating

- Go to definition for functions, macros, and private variables
- Find all references to functions and global variables in the project, in any form: `FUNC`, `EFUNC`, `GVAR`, `QGVAR`, or the full name
- Call hierarchy: what calls a function, and what it calls
- How often each function is used, above its file and its `PREP`
- Rename private variables
- Search for functions, and an outline of config classes, functions, and macros
- Links for includes and paths

### Arma files

- Viewers for `.paa` textures, `.p3d` models, and `.wss` sounds
- Convert images and audio from the right-click menu in the explorer
- **Show Processed** shows a file after preprocessing, and **Show Compiled** shows the compiled SQF
- **Copy Arma Path** copies the in-game path of a file
- **Open Last RPT** opens the latest Arma 3 log

## Problems

The log of the extension is in the **Output** panel of VS Code. Report problems on [GitHub](https://github.com/BrettMayson/HEMTT/issues), or ask in `#hemtt` on the [ACE3 Discord](https://acemod.org/discord).
