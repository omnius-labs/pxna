# Velopack installs per user, replaces only `current` on an update, and removes the whole install directory on an uninstall

**Source: Literature only** (docs.velopack.io / 2026-12-09)

One item of [knowledge.md](../knowledge.md).

## Fact

On Windows, the `Setup.exe` that `vpk pack` builds installs per user into `%LocalAppData%\{packId}` and needs no elevation; `Setup.exe --installto {dir}` installs elsewhere.
The install directory holds `current\` with the application's files, `Update.exe`, and a stub of the main executable at its root.
An update replaces only `current\`, so files that the application writes inside `current\` are lost on the next update, while files elsewhere in the install directory survive it.
An uninstall runs the application's uninstall hook, removes the shortcuts that point into the install directory, and then removes the whole `%LocalAppData%\{packId}` folder, including files outside `current\`.
Files outside the install directory survive an uninstall.
By default, the installer creates shortcuts on the desktop and at the root of the Start menu; `--shortcuts` chooses the places, and `Startup` is one of them.
The main executable given by `--mainExe` handles Velopack's hooks; it has to call `VelopackApp` first in `main` and exit quickly when started for a hook, within 30 seconds for install and uninstall and 15 seconds for an update.

This holds for the `Setup.exe` installer; an MSI built with `--msi` has its own install location options.

## Evidence

The documentation pages below, read on 2026-12-09.

- https://docs.velopack.io/packaging/operating-systems/windows : "The Setup.exe installer is per-user and installs to %LocalAppData%\{packId}, so it does not require elevation"
- https://docs.velopack.io/integrating/overview : the layout of `current`, `Update.exe`, and the stub, "During updates, only the `current` folder is replaced", the main executable that handles the hooks, and the time limits of the hooks
- https://docs.velopack.io/integrating/uninstalling : the uninstall removes the entire install directory
- https://docs.velopack.io/integrating/preserved-files : files one level above `current` persist through updates and are erased on uninstall, and files outside the install directory survive an uninstall
- https://docs.velopack.io/integrating/shortcuts : the default shortcut locations and `--shortcuts`
- https://docs.velopack.io/packaging/installer : `--installto`, and that an installation from `--msi` updates through `Update.exe` as well

## Implications

The Windows package keeps its configuration and state in `%LOCALAPPDATA%\Pxna`, outside the install directory, and uses the package id `OmniusLabs.Pxna` so that the two never coincide ([design.md §9.4](../design.md#94-windows-package), [design.md §11.1](../design.md#keep-the-windows-configuration-and-state-outside-the-install-directory)).
If the package id were `Pxna`, an uninstall would delete the owner's ratings, tags, and settings.
Because the owner can install elsewhere with `--installto`, the daemon finds the bundled components relative to its own executable rather than from paths written into `config.toml` ([design.md §11.1](../design.md#locate-bundled-components-by-the-distribution)).
The tray is the main executable, so it handles the hooks, including removing its login entry on uninstall ([design.md §9.4](../design.md#94-windows-package)).
