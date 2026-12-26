# Preprocessor

HEMTT will provide warnings for common issues in your config, in both the preprocessing and rapifying stages.

## Warning Suppression

To suppress a preprocessor warning, or a lint, use the following structure:

```cpp
#pragma hemtt suppress { warning code } { scope = line }
```

The warning code can be one of the following:

| Code | Description |
| ---- | ----------- |
| pw3_padded_arg | Padded argument in a macro call |
| sqf.{ lint } | Any of the [SQF lints](sqf.md), such as `sqf.unreachable_code` |
| config.{ lint } | Any of the [config lints](config.md), such as `config.unused_external` |

Lints have the same names as in `lints.toml`. A lint is suppressed when the code it reports starts in the scope.

```sqf
#pragma hemtt suppress sqf.if_not_else
if (!_ready) then { hint "wait" } else { hint "go" };
```

The scope can be one of the following, if not specified, the scope will be `line`.

| Scope | Description |
| ----- | ----------- |
| line | Suppresses the warning for the next line of code or empty line, directives are skipped |
| file | Suppresses the warning for the remainder of the current file, not including includes |
| config | Suppresses the warning for the remainder of the current config, including includes |

## Preprocessor Flags

HEMTT provides a few preprocessor flags to control the behavior of the preprocessor.

| Flag | Description |
| ---- | ----------- |
| pw3_ignore_format | Ignores padded arguments in `ARR_N`, `WARNING_N`, `TRACE_N`, `FORMAT_N`, etc. macros |
| pe23_ignore_has_include | Assume any `#if __has_include` is false |
| pe26_ignore_unsupported_builtin | Assume any `#if`, `#ifdef` or `#ifndef` using a built-in macro HEMTT does not support (e.g. `__GAME_VER_MIN__`) is false. The file is not rapified or compiled to SQFC, so the game evaluates the condition |

The scope of these flags is the same as the warning suppression scope.

## Preprocessor Warnings

### [PW1] Redefine Macro

This warning is emitted when a macro is defined more than once.

```cpp
#define FOO 1
#define FOO 2
```

It may also appear when a macro is defined in a file that is included more than once.

```cpp
// foo.hpp
#define FOO 1

// bar.hpp
#include "foo.hpp"
#include "foo.hpp"
```

### [PW2] Invalid Config Case

This warning is emitted when `config.cpp` is not all lowercase, e.g. `Config.cpp`.

### [PW3] Padded Argument

This warning is emitted when an argument to a macro is padded with spaces.

```cpp
#define INTRODUCTION(var1, var2) var1, meet var2
INTRODUCTION(Jim, Bob)
```

This would produce `Jim, meet  Bob` instead of `Jim, meet Bob`. (Note the extra space before `Bob`).

By default, all macros are checked, but a flag can be set to ignore `ARR_N`, `WARNING_N`, `TRACE_N`, `FORMAT_N`, etc. macros.

```cpp
#pragma hemtt flag pw3_ignore_format { scope = line }
```

### [PW4] Include Case

This warning is emitted when the case of an `#include` path is not the same as the name of the file on disk. HEMTT ignores the case, but other tools will not find the file on case-sensitive file systems.

### [PW5] Undefine of an Undefined Macro

This warning is emitted when `#undef` is used on a macro that is not defined.

### [PW6] Forward Slash in Include

This warning is emitted when an `#include` path uses `/`. Arma expects `\`.

```cpp
#include "data/macros.hpp" // Incorrect
#include "data\macros.hpp" // Correct
```

## Preprocessor Errors

These can't be suppressed.

| Code | Description |
| ---- | ----------- |
| PE1 | Unexpected token |
| PE2 | Unexpected end of file |
| PE3 | Expected an identifier, such as the name of a macro after `#define` |
| PE4 | Unknown directive |
| PE5 | The arguments of a `#define` are not separated by commas |
| PE6 | A built-in macro is defined or undefined |
| PE7 | `#if` is used on a macro that has no value or that has arguments, use `#ifdef` |
| PE8 | `#if` is used on a macro that is not defined |
| PE9 | A macro is called with the wrong number of arguments |
| PE10 | A macro with arguments is used without them |
| PE11 | A macro without a value is used as a value, or is called with arguments |
| PE12 | The file of an `#include` was not found |
| PE13 | The path of an `#include` is not in `""` or `<>` |
| PE14 | There is something after the path of an `#include` |
| PE15 | Invalid operator in an `#if`, it can be `==`, `!=`, `<`, `>`, `<=` or `>=` |
| PE16 | The values in an `#if` can't be compared with its operator, `<`, `>`, `<=` and `>=` only support numbers |
| PE17 | An `#if` has more than one `#else` |
| PE18 | An `#if` has no `#endif` |
| PE19 | Unknown `#pragma hemtt` command |
| PE20 | Unknown scope in a `#pragma hemtt` |
| PE21 | Unknown code in a `#pragma hemtt suppress` |
| PE22 | Unknown flag in a `#pragma hemtt flag` |
| PE23 | `__has_include` is used, which prevents the file from being rapified. See the `pe23_ignore_has_include` [flag](#preprocessor-flags) |
| PE24 | The file could not be parsed |
| PE25 | `__EXEC` is not supported |
| PE26 | A built-in macro that HEMTT does not support is used. See the `pe26_ignore_unsupported_builtin` [flag](#preprocessor-flags) |
| PE27 | `#endif` without an `#if` |
| PE28 | `#else` without an `#if` |
| PE29 | A file includes itself, directly or through another file |
