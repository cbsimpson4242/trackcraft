# Contributing

For workstation development, follow the [native DAW design](docs/native-daw.md). Keep session state, timing, recording, processing and export in the native core. Test changes through the shared engine; browser-only controls, CLI commands and offline renders alone do not qualify a desktop workflow. Add deterministic fixtures and regression tests for audio changes, including corrupt file cases where relevant.

The 0.2 reference editor uses plain JavaScript, CSS and HTML. Use a recent Chromium on Linux to check it. Keep browser imports local and offline. The launcher and installer must start the Rust desktop application without browser fallback. The desktop package must pass the [browser-free release test](docs/native-daw.md#browser-free-release-test) through its own installed application menu entry.

Run the checks in README.md. Test the folder and packaged HTML. Preserve compatibility with TRKCRF01 projects. Keep source buffers immutable. Report any unsupported or lossy conversion. Label native-only and browser-only functions in the manual.

Submit original code under GPL-3.0-or-later. Document the origin and redistribution rights of dependencies and assets. Do not commit user media, machine identifiers, account details, live screenshots, personal data, credentials or private paths. Use generated audio fixtures. Do not include untrusted plugins in bug reports. Report security issues privately to the project maintainers when the public repository is established.
