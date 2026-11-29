# winget

Lific is in the Windows Package Manager community repository as
`VoidNullable.lific`. Users install with:

```powershell
winget install VoidNullable.lific
```

The package installs the release's `lific-windows-x86_64.exe` as a portable
command, so `lific` lands on the PATH with no installer. It depends on the
Microsoft Visual C++ 2015+ runtime, which winget installs first.

A community contributor added it at 2.11.1 in
[microsoft/winget-pkgs#456638](https://github.com/microsoft/winget-pkgs/pull/456638).

## How new versions get there

Nothing in this repository submits them. [Dumplings](https://github.com/SpecterShell/Dumplings),
a community bot, watches the GitHub releases (its task is
`Tasks/VoidNullable.lific` in that repository) and opens the winget-pkgs pull
request for each new version. For 3.0.0 it opened
[#491096](https://github.com/microsoft/winget-pkgs/pull/491096) within hours of
the release, and Microsoft merged it the same day.

Until 3.0.0 the release workflow had its own `winget` job running Komac. Its
pull request ([#491090](https://github.com/microsoft/winget-pkgs/pull/491090))
was closed as a duplicate of the bot's, so the job was removed. Do not add it
back: a second submitter only produces duplicates for the moderators to close.

## Release checklist

A day or two after a release, check that the version reached winget:

```bash
gh pr list --repo microsoft/winget-pkgs --search "VoidNullable.lific" --state all
```

If no pull request for the new version appears, the bot may have broken on a
change to the release assets (for example a renamed Windows binary). Submit it
by hand with [Komac](https://github.com/russellbanks/Komac):

```bash
GITHUB_TOKEN=... komac update VoidNullable.lific --version X.Y.Z \
  --urls https://github.com/VoidNullable/lific/releases/download/vX.Y.Z/lific-windows-x86_64.exe \
  --submit
```

`GITHUB_TOKEN` is a classic personal access token with only the `public_repo`
scope; Komac pushes to that account's fork of winget-pkgs and opens the pull
request from it.

## Stale description

The manifest's description is copied forward from version to version, including
its claims (the MCP tool count and token figure). When those change, comment on
the bot's pull request or open a separate manifest update.
