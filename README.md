# NeoCal

Type expressions with precedence, brackets, powers, `%`, `!`, functions, `π`, `e` and `ans`; the result previews as you type, and a history panel recalls past results. Basic and scientific keypads. In a small window, a tile beside others say, the history gives way and the keys stand closer together, down to 220 by 280.

Part of [Neo](https://github.com/neo-desk/toolkit), whose toolkit and shared parts it takes at the revision named in `Cargo.toml`.

```sh
cargo run                         # run it from here
cargo xtask install               # build it and add it to this computer's app launcher, following stable
cargo xtask install --from stable # or install the newest release (or --from nightly)
cargo xtask uninstall
cargo test
```

## Releases and updates

A tag `vX.Y.Z` matching the version in `Cargo.toml` releases that version on the **stable** channel; `main` is released every night it changes on the **nightly** channel, as the pre-release tagged `nightly` (`.github/workflows/release.yml`). An installed NeoCal looks at its channel when it starts, and installs anything newer to run from the next time it opens; while it runs, a notification says when something new is out. Its settings (⌘, or Ctrl+,) choose the channel, or Settings ▸ Updates does for every Neo app.
