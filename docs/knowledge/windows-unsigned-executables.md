# Smart App Control blocks unsigned executables without reputation, and no signature gives instant SmartScreen reputation

**Source: Literature only** (Microsoft Learn and Microsoft Support / 2026-12-09)

One item of [knowledge.md](../knowledge.md).

## Fact

Smart App Control on Windows 11, in enforcement mode, runs an application only when Microsoft's app intelligence service recognizes it or when it is signed with a certificate from a CA in the Microsoft Trusted Root Program.
An unsigned executable, or one with an invalid signature, is blocked unless it has positive reputation, and there is no way to make an exception for one application; the user can only turn Smart App Control off.
In evaluation mode, Windows turns Smart App Control off by itself for users who appear to be developers or corporate users, and recent updates let a user turn it on again without a clean installation where the device allows it.

SmartScreen warns when a downloaded executable has no reputation.
A signature, whether OV, EV, or Azure Artifact Signing, shows the publisher's name but does not give reputation at once: reputation builds with downloads, which can take several weeks and hundreds of clean installs.
EV certificates stopped bypassing SmartScreen in 2024.

Azure Artifact Signing, formerly Trusted Signing, costs about USD 9.99 a month and is open to organizations in the USA, Canada, the EU, and the UK, and to individual developers only in the USA and Canada.
The Microsoft Store re-signs an MSIX package after certification, but an MSI or EXE installer submitted to the Store has to be signed by the publisher with a certificate from a CA in the Trusted Root Program.

Smart App Control checks every executable, not only those downloaded from the internet, so it also applies to files that an updater writes.
SmartScreen's reputation check is about downloaded files, and the pages do not say how it treats files that an updater downloads itself.

## Evidence

The pages below, read on 2026-12-09, with the update dates they show.

- https://learn.microsoft.com/en-us/windows/apps/develop/smart-app-control/overview (2026-10-06): what enforcement mode allows, and that unknown unsigned code is blocked by default
- https://learn.microsoft.com/en-us/windows/apps/develop/smart-app-control/code-signing-for-smart-app-control (2026-09-28): that only certificates from trusted providers count, with Artifact Signing as the preferred way
- https://support.microsoft.com/en-us/topic/what-is-smart-app-control-285ea03d-fa88-4d56-882e-6698afdb7003 (no date shown): "There is currently no way to bypass Smart App Control protection for individual apps", and turning it on again without a clean installation
- https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation (2026-08-17): reputation builds over time even when signed, EV no longer bypasses SmartScreen, Smart App Control may supersede SmartScreen on Windows 11, and "Smart App Control signature checks apply to all executable files, not just those downloaded from the Internet"
- https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options (2026-11-10): the eligibility of Artifact Signing, its price, that the EV bypass was removed in 2024, and that the Store re-signs MSIX but not an MSI or EXE installer

## Implications

The Windows package is not signed, so its installer shows a SmartScreen warning, and on a machine where Smart App Control enforces, the installer, the tray, and the daemon, including those an update writes, are blocked until they have reputation ([design.md §9.4](../design.md#94-windows-package)).
Signing is deferred with the options and the conditions for deciding in [design.md §11.2](../design.md#signing-the-windows-executables).
