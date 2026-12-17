# Inspector

HEMTT inspects SQF to find undefined variables, wrong argument types, and other issues reported by the [SQF lints](../lints/sqf.md). It knows every command from the [Arma 3 wiki](https://github.com/hemtt/wiki). These options let it use what is known about functions as well, and are all optional.

```toml,fp=.hemtt/project.toml
[inspector]
header_regex = "ace"
check_function_calls = ["cba_", "bis_"]
vars_to_ignore = ["_fnc_scriptName"]
```

## Function Headers

HEMTT can read the header comment of your functions, to know the types of the arguments and of the return value. Set `header_regex` to the name of a supported format:

- `ace`, used by [ACE3](https://ace3.acemod.org/wiki/development/coding-guidelines)
- `cba`, used by [CBA A3](https://github.com/CBATeam/CBA_A3)

```sqf
/*
 * Author: You
 * Bananize a unit.
 *
 * Arguments:
 * 0: Unit <OBJECT>
 * 1: Speed <NUMBER> (default: 10)
 *
 * Return Value:
 * Was bananized <BOOL>
 *
 * Public: Yes
 */
params ["_unit", ["_speed", "fast", [""]]]; // the header says this is a number
```

For another format, `header_regex` can be a regular expression that matches the header, with the named groups `arg` for the arguments and `ret` for the return value. `header_line_regex` is then required, and matches a line of the arguments, with the named groups `index` (optional) and `info`.

## Function Calls

HEMTT can check the arguments passed to the functions of Arma 3, ACE3, ACRE2, CBA A3, TFAR and Zeus Enhanced, using their documentation. It is off by default, since the documentation of a function is not always accurate.

```toml,fp=.hemtt/project.toml
[inspector]
check_function_calls = ["cba_", "bis_fnc_"]
```

This checks the functions that start with one of the prefixes. Use `true` to check every function HEMTT knows.

With `true`, functions that start with the prefix of your project are not checked, because the version HEMTT knows may be older than your code. Add your prefix to the list to check them anyway.

## Ignored Variables

`vars_to_ignore` lists variables that are never reported as undefined. It replaces the default list:

- `_fnc_scriptName` and `_fnc_scriptNameParent`, from `CfgFunctions`
- `_thisEvent`, `_thisEventHandler`, `_thisArgs` and `_thisScriptedEventHandler`, set by the engine for event handlers
