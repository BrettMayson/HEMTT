# Format Configuration

The `[format]` section in `.hemtt/project.toml` controls how [`hemtt format`](../commands/format.md), and formatting in an editor with the HEMTT extension, format SQF and config files.

```toml,fp=.hemtt/project.toml
[format]
indent = 4
exclude = ["addons/main/generated/*"]
```

Only white space is changed. Where lines end, columns that are aligned, and whether a condition on several lines is indented, is up to the author.

## indent

The number of spaces for each level, from 1 to 16, or `"tab"`. The default is `4`.

```toml,fp=.hemtt/project.toml
[format]
indent = "tab"
```

## exclude

Files that are not formatted, as glob patterns relative to the project. The default is an empty array.
