# Your First Mod

This guide creates a small Arma 3 mod with HEMTT, checks it for mistakes, and builds a signed release. The mod shows a message when a mission starts.

You need [HEMTT](installation/index.md), and a text editor. We recommend VS Code with the [HEMTT extension](vscode.md).

## 1. Create the project

In a terminal, run:

```bash
hemtt new my_mod
cd my_mod
```

HEMTT asks for the name of the mod, the author, a prefix, and a license. The prefix is a short, unique name, such as `abe` for "Advanced Banana Environment". It keeps your files and functions apart from those of other mods. They can also be given as [options](commands/new.md#without-prompts).

This creates the project's settings in `.hemtt/project.toml`. Add a version to the end of that file:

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

## 2. Add an addon

A mod is made of one or more addons. Each folder in `addons` becomes one PBO, the file format that Arma 3 loads.

Create the folder `addons/main`, with these three files. The examples use the prefix `abe`, replace it with your own.

`$PBOPREFIX$` sets where the addon's files are found in the game:

```text,fp=addons/main/$PBOPREFIX$
z\abe\addons\main
```

`config.cpp` tells the game about the addon. `CfgPatches` is required, and `CfgFunctions` adds a function that runs when a mission starts:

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

class CfgFunctions {
    class abe {
        class main {
            file = "z\abe\addons\main\functions";
            class hello {
                postInit = 1;
            };
        };
    };
};
```

`fn_hello.sqf` is the function, written in SQF, the scripting language of Arma 3:

```sqf,fp=addons/main/functions/fn_hello.sqf
if (!hasInterface) exitWith {};

systemChat format ["Hello %1, welcome to the Advanced Banana Environment", name player];
```

## 3. Check for mistakes

```bash
hemtt check
```

HEMTT reads every config and script, and shows where a problem is and how to fix it. This takes seconds, so run it often. With the [VS Code extension](vscode.md), you see the same problems while typing.

## 4. Try it in the game

```bash
hemtt launch
```

This builds the mod and starts Arma 3 with it loaded. Open the Eden Editor, place a player, and play the scenario. The message appears in the chat.

See [`hemtt launch`](commands/launch.md) to load other mods, such as CBA_A3, at the same time.

## 5. Release it

```bash
hemtt release
```

HEMTT builds and signs the mod, and creates a zip in `releases`. Signing is automatic, there are [no keys to manage](configuration/private-keys.md).

Use [`hemtt publish`](commands/publish.md) to build and upload the mod to the Steam Workshop.

## Already have a mod?

HEMTT works with existing mods. Add a `.hemtt/project.toml` with the `name` and `prefix` of the mod, put each addon in its own folder in `addons`, and make sure each has a `$PBOPREFIX$` file. Then run `hemtt check`.

## Next steps

- [Configuration](configuration/index.md): all settings of a project
- [Commands](commands/index.md): everything HEMTT can do
- [Lints](lints/index.md): the problems HEMTT finds
- [Arma 3 Tools](installation/arma3tools.md): needed to binarize models and terrain
