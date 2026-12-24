# HEMTT

<div align="center">
  <img src="book/logo.png" alt="HEMTT Logo" width="200" />
</div>

> **The build tool, linter, and VS Code extension for Arma 3 mods**

[![GitHub Release](https://img.shields.io/github/v/release/brettmayson/hemtt?style=flat-square&label=Latest)](https://github.com/BrettMayson/HEMTT/releases)
[![HEMTT Downloads](https://img.shields.io/github/downloads/BrettMayson/HEMTT/total.svg?style=flat-square&label=Downloads)](https://github.com/BrettMayson/HEMTT/releases)
[![Codecov](https://img.shields.io/codecov/c/github/brettmayson/hemtt?style=flat-square&label=Coverage)](https://app.codecov.io/gh/brettmayson/hemtt)
[![ACE3 Discord](https://img.shields.io/badge/Discord-Join-darkviolet.svg?style=flat-square)](https://acemod.org/discord)

HEMTT is a free, open source build tool for Arma 3 mods, on Windows, Linux, and macOS. It checks your SQF and configs for mistakes, builds and signs your PBOs, launches the game for testing, and publishes to the Steam Workshop. It replaces tools like Addon Builder and pboProject, and is used by [ACE3](https://github.com/acemod/ACE3), [CBA_A3](https://github.com/CBATeam/CBA_A3), and [ACRE2](https://github.com/IDI-Systems/acre2).

**New to Arma 3 modding?** Start with [Your First Mod](https://hemtt.dev/getting-started.html).

---

## ✨ Key Features

- **Fast, Parallel Builds** - Build large mods efficiently with multi-threaded processing
- **Comprehensive Linting** - Catch errors early with built-in checks for SQF, configs, and stringtables
- **Powerful Scripting** - Extend HEMTT with Rhai scripts for custom build hooks and workflows
- **Smart Utilities** - Built-in tools for PAA conversion, audio processing, config inspection, and more
- **VS Code Extension** - See errors while you type, with completion, navigation, and viewers for Arma files, in the official [HEMTT extension](https://marketplace.visualstudio.com/items?itemName=BrettMayson.hemtt)
- **Works with AI Agents** - Agents can find and fix their own mistakes with `hemtt check`, see [AI Agents](https://hemtt.dev/ai-agents.html)
- **GitHub Integration** - Native support for GitHub Actions and easy CI/CD workflows
- **PAA Viewer** - Browser extension to preview `.paa` files directly on GitHub
- **Best Practices First** - Opinionated design that encourages modern modding workflows

---

## 🚀 Quick Start

### Installation

HEMTT is supported on Windows, Linux, and macOS. Follow the instructions on the [installation page](https://hemtt.dev/installation) to get started.

### Create a New Mod

Add HEMTT to an existing mod or create a new one with:

```bash
hemtt new my-awesome-mod
cd my-awesome-mod
```

### Build Your Mod

```bash
# Check for errors without building
hemtt check

# Development build
hemtt dev

# Release build
hemtt release
```

### Launch with Arma 3

```bash
hemtt launch
```

HEMTT has a [powerful launch system](https://hemtt.dev/commands/launch) that can start Arma 3 with your mod loaded, along with any additional mods or parameters you specify in your configuration. Easily test compatibility with other mods and CDLCs.

---

## 🧩 VS Code Extension

The official [HEMTT extension](https://marketplace.visualstudio.com/items?itemName=BrettMayson.hemtt) brings the checks of HEMTT into VS Code, for SQF and configs:

- Errors, lints, and quick fixes while you type
- Completion and wiki documentation for SQF commands, and your own functions and macros
- Go to definition, find references, and rename
- Viewers for PAA, P3D, and WSS files

```bash
code --install-extension BrettMayson.hemtt
```

Read more in the [documentation](https://hemtt.dev/vscode.html).

---

## 📖 Complete Documentation

Everything you need is available at **[hemtt.dev](https://hemtt.dev)**

### Core Topics

- [Installation & Setup](https://hemtt.dev/installation)
- [Your First Mod](https://hemtt.dev/getting-started.html)
- [VS Code Extension](https://hemtt.dev/vscode.html)
- [AI Agents](https://hemtt.dev/ai-agents.html)
- [Project Configuration](https://hemtt.dev/configuration)
- [All Commands](https://hemtt.dev/commands)
- [Hook Scripting](https://hemtt.dev/rhai/hooks)
- [Linting Rules](https://hemtt.dev/lints)

### Utilities

- Audio processing (inspect, convert, compress)
- PAA/P3D conversion and inspection
- Config derapification
- PBO extraction and unpacking
- SQF formatting

---

## 🔧 Example: GitHub Actions Workflow

Automatically build and release your mod on every push:

```yaml
name: Build

on: [push]

jobs:
    build:
        runs-on: ubuntu-latest
        steps:
            - uses: actions/checkout@v7
            - name: Setup HEMTT
              uses: arma-actions/hemtt@v1
            - name: Run HEMTT build
              run: hemtt release
            - name: Upload Release
              uses: actions/upload-artifact@v7
              with:
                  name: my-mod-latest
                  path: releases/*.zip
```

---

## 🌐 Browser Extensions

View `.paa` files directly on GitHub!

| [Firefox](https://addons.mozilla.org/en-US/firefox/addon/hemtt/) | [Chrome](https://chromewebstore.google.com/detail/glhbbnnlagbnmkclalflihdnfhbjmmip) |
| -- | -- |
| [![Mozilla Add-on Rating](https://img.shields.io/amo/rating/hemtt?style=flat-square)](https://addons.mozilla.org/en-US/firefox/addon/hemtt/) | [![Chrome Web Store](https://img.shields.io/chrome-web-store/rating/glhbbnnlagbnmkclalflihdnfhbjmmip?style=flat-square)](https://chromewebstore.google.com/detail/glhbbnnlagbnmkclalflihdnfhbjmmip) |

---

## 💬 Community

Have questions? Join #hemtt in the [ACE3 Discord](https://acemod.org/discord) to connect with other modders and get help.

---

## 📜 Attribution

File icons contain elements made in whole or in part by [Freepik - Flaticon](https://www.flaticon.com/authors/freepik)
