# Custom Commands

> [!CAUTION]
> You are reading about an advanced and niche feature. This is specific for projects using Intercept and injecting custom SQF commands. This is not a feature that is commonly used.

Custom commands are defined using yaml inside the `.hemtt/commands` directory. The file name should be the name of the command, but this is not enforced. The command name will be taken from the defined name in the yaml file.

For reference, you can find all of Arma 3's commands in the [wiki](https://github.com/hemtt/wiki/tree/dist/commands) repo on the `dist` branch, under the hemtt organization.

```yaml,fp=.hemtt/commands/bananize.yaml
name: bananize
description: Bananize the player, forcing them to only throw bananas.
syntax:
- call: !Unary unit
  ret:
    - Boolean
    - The success of the bananization
  right: !Item
    name: unit
    desc: The unit to bananize
    type: Object
argument_loc: Global
effect_loc: Global
examples:
- <sqf>bananize player</sqf>
```

A binary command uses `call: !Binary`, and describes the argument before its name with `left`. Arguments that are arrays use `!Array`:

```yaml,fp=.hemtt/commands/throwBanana.yaml
name: throwBanana
description: Throw a banana at a position.
syntax:
- call: !Binary
  - unit
  - - position
    - speed
  ret:
    - Nothing
    - Nothing
  left: !Item
    name: unit
    type: Object
  right: !Array
  - !Item
    name: position
    type: Position3dASL
  - !Item
    name: speed
    type: Number
    optional: true
argument_loc: Local
effect_loc: Global
examples:
- <sqf>player throwBanana [getPosASL cursorObject, 10]</sqf>
```

> [!NOTE]
> Before HEMTT 1.25, arguments were described in a `params` list. It is now ignored with a warning, and HEMTT will not check the arguments of the command until it is replaced with `left` and `right`.
