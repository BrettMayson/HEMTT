# Private Keys

**You almost certainly do not need this page.** HEMTT signs your mod for you, without any setup.

Servers use signatures to decide which PBOs players may join with. A mod is signed with a private key, and server admins install the matching public key, the `.bikey`.

By default, HEMTT creates a new private key for every release, signs the PBOs, and never writes the private key to disk. There is nothing to store, and nothing that can leak. Each `.bikey` allows one release of one mod, so server admins decide exactly what they allow.

HEMTT can also sign every release with one reusable private key. **We recommend against it.** It is less secure, and takes control away from server admins.

## You think you need one, but you don't

- **"I want to release from CI."** The default keys work in CI, with no secrets to set up.
- **"Several people make our releases."** Anyone on the team can run `hemtt release`. There is no key to share.
- **"I want one key for all of my mods."** Then servers can't allow one of your mods without allowing all of them. Admins have dropped every mod from an author because of this. HEMTT only lets a key be used in one project.
- **"My mod has optional addons, they belong together."** Optional for players is not optional for servers: if the key of the main mod also covers an optional, the admin can't refuse it. By default, HEMTT builds each addon in `optionals` as its own mod with its own key, so admins can choose. With a reusable key, they all share that key.
- **"Admins shouldn't have to install a new key for each update."** They have to update the mod on the server anyway, and the new `.bikey` comes with it, in the `keys` folder. Replacing the key is what stops players from joining with the old version.
- **"Players should be able to join with the old version while they update."** Admins can allow that by keeping the old `.bikey` for a while. That should be their choice, not yours.
- **"I only changed one PBO."** Release a new version of the whole mod. HEMTT signs everything again for you.
- **"It proves that the mod is really from me."** It doesn't. Anyone can create a key with any name. Players and admins trust where they downloaded the mod from, such as your Workshop page.
- **"Other guides say to create a key with DSCreateKey and keep it."** Those guides are for signing by hand. HEMTT does all of it for you.

## The risks

What is left is convenience: server admins install your `.bikey` once, and never have to replace it. In return:

- **A leaked key can sign anything as your mod.** Whoever has it and its password can sign any PBO, including cheats, and every server with your `.bikey` will accept it.
- **A leaked key can not be revoked.** It keeps working until every server admin has removed your old `.bikey`. You can't do that for them, and you may not know who they are.
- **Old releases stay valid.** Servers accept PBOs from every release signed with the key, so players can join with an outdated version, or a mix of versions. Admins can't block a broken release without blocking all of them.
- **Admins can't refuse your optionals.** Every addon in `optionals` is signed with the same key as the main mod.
- **You have to look after it.** If the key or its password is lost, you need a new key, and every server has to install the new `.bikey`.

> [!CAUTION]
> If you are not sure whether you need a reusable key, you don't. The rest of this page is for projects that have weighed these risks, and still have a reason to use one.

## What HEMTT does to protect the key

- The key file is encrypted with a generated password.
- The key only works with HEMTT, in the project it was created for. HEMTT checks the project's `name`, `prefix` and first commit.
- The key must match `private_key_hash` in `project.toml`.
- HEMTT refuses to build if a private key in the project is tracked by git, or was ever committed.
- HEMTT refuses to use the key in CI, unless you allow it.

These checks prevent mistakes. They do not stop someone who has both the file and the password, as they can decrypt the key and use it without HEMTT.

## Creating a key

1. Choose the authority, the name of the key that server admins will see. It defaults to the project's `prefix`. With a reusable key, the version is not added to it.

   ```toml,fp=.hemtt/project.toml
   [signing]
   authority = "abe"
   ```

2. Run [`hemtt keys generate`](../commands/keys/generate.md) on your own computer, in the root of the project. Do not do this in CI, as the password is printed.

3. Store the password in a password manager when it is shown. It is only shown once, and can not be recovered.

4. Add the printed `private_key_hash` to `project.toml`. The hash is not a secret and should be committed.

   ```toml,fp=.hemtt/project.toml
   [signing]
   authority = "abe"
   private_key_hash = "..."
   ```

5. Check that `.gitignore` contains both of these lines, and commit it. HEMTT adds the first for you, but refuses to build with a key in the project unless both are there.

   ```gitignore
   *.hemttprivatekey
   *.biprivatekey
   ```

   `abe.hemttprivatekey` should not show up in `git status`.

6. Keep a backup of the key file, stored separately from the password.

## Using a key locally

Keep the key file in the root of the project, and run `hemtt release`. HEMTT asks for the password. This is the safest way to use a reusable key.

- Never commit the key, or send the key or password over chat or email.
- Give it to as few people as possible. Anyone who had it can still use it after leaving the team.
- Do not keep the password in a file next to the key.
- Only publish the contents of `releases` or `.hemttout/release`. Never zip the project folder, as it contains the key.

### Using a script

When stdin is piped, HEMTT reads the password from its first line. Pipe it directly from your password manager, for example with the 1Password CLI:

```bash
op read "op://Private/abe signing key/password" | hemtt release
```

Do not type the password into the command, such as `echo my-password | hemtt release`. It would be saved in your shell history.

`hemtt publish` reads the password the same way. It does not ask for confirmation when stdin is piped, so run `hemtt publish --dry-run` first.

## Using a key in CI

> [!CAUTION]
> In CI, the key and its password are both available to the same job. Anything that runs in that job can take them: every action, every dependency, and your own scripts and hooks. Encrypting the key does not help against this.

First consider the alternatives:

- Use the default keys in CI.
- Use CI to check and build, and run `hemtt release` locally.

If you do need the key in CI, all of the following matter:

- **Only use it in a release job.** Other jobs should build with `hemtt build`, or `hemtt release --no-sign`, which do not need the key.
- **Require approval.** Store the key and password as secrets of a protected environment, not of the repository. Otherwise, anyone who can push a branch can change the workflow to print them.
- **Never give it to pull requests.** Do not use the key in workflows triggered by `pull_request` or `pull_request_target`.
- **Run as little as possible in the job.** Pin actions to a full commit hash, as tags can be changed to point at other code. Review changes to workflows and to `.hemtt` as carefully as the key itself.
- **Use GitHub-hosted runners**, or others that are erased after each job. Files can be left behind on a self-hosted runner.
- **Never upload the project folder** as an artifact or cache, as it contains the key.

### Example for GitHub Actions

1. In the repository settings, create an environment named `release`. Add required reviewers, and limit it to the tags you release from. Private repositories may need a paid GitHub plan for this.

2. Add the key and password as secrets of that environment. The key file is binary, so it is stored as base64. With the GitHub CLI:

   ```bash
   base64 < abe.hemttprivatekey | gh secret set HEMTT_PRIVATE_KEY --env release
   gh secret set HEMTT_PRIVATE_KEY_PASSWORD --env release # Asks for the password
   ```

3. Allow the key to be used in CI:

   ```toml,fp=.hemtt/project.toml
   [signing]
   authority = "abe"
   private_key_hash = "..."
   allow_private_key_in_ci = true
   ```

4. Add the release workflow. Replace each `<commit hash>` with the full hash of the version you reviewed.

   ```yaml
   name: Release

   on:
     push:
       tags:
         - "v*"

   permissions:
     contents: read

   jobs:
     release:
       runs-on: ubuntu-latest
       environment: release
       steps:
         - uses: actions/checkout@<commit hash>
           with:
             fetch-depth: 0 # HEMTT checks the first commit of the project
             persist-credentials: false

         - uses: arma-actions/hemtt@<commit hash>

         - name: Release
           shell: bash
           env:
             PRIVATE_KEY: ${{ secrets.HEMTT_PRIVATE_KEY }}
             PASSWORD: ${{ secrets.HEMTT_PRIVATE_KEY_PASSWORD }}
           run: |
             trap 'rm -f abe.hemttprivatekey' EXIT
             printf '%s' "$PRIVATE_KEY" | base64 -d > abe.hemttprivatekey
             unset PRIVATE_KEY
             printf '%s\n' "$PASSWORD" | hemtt release

         - uses: actions/upload-artifact@<commit hash>
           with:
             name: release
             path: releases/*.zip
   ```

The file must be named `{authority}.hemttprivatekey`. The secrets are only set on the step that needs them, and the key is deleted before any later step runs.

If HEMTT reports that the git hash does not match, check that `fetch-depth: 0` is set. Without it, only the latest commit is downloaded.

## If a key is leaked

Treat the key as leaked if it was ever pushed to a repository, even a private one, or if a CI job that used it ran something you don't trust. Deleting the file in a new commit is not enough, as it is still in the history. Changing the password does not help either, as the old file still works with the old password.

1. Stop using the key, and delete it from your CI secrets.
2. Remove `private_key_hash` and `allow_private_key_in_ci` from `project.toml` to return to the default keys. If you still need a reusable key, set a new `authority`, such as `abe_2`, and [create a new key](#creating-a-key). The new name lets server admins tell the keys apart, and HEMTT refuses a key with the same file name as one that was committed.
3. Release a new version.
4. Tell server admins to **delete the old `.bikey`**, and install the new one. Until they do, their servers accept anything signed with the leaked key.

Follow the same steps when someone who had the key and password leaves the team, or if you lose either of them. If the key was only lost, server admins can keep the old `.bikey` for as long as they want to allow the old releases.
