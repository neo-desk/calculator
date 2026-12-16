//! Project tasks for NeoCal: `cargo xtask install`, `install --from stable`,
//! `uninstall`, `icons`, `package` and `manifest`. See `neo_xtask`.

use std::process::ExitCode;

use neo_theme::{Color, icons};
use neo_xtask::{AppInfo, Project};

const APPS: &[AppInfo] = &[
    AppInfo { bin: "neo-calculator", id: "org.neo.Calculator", name: "NeoCal", former: "Neo Calculator", glyph: icons::CALCULATOR, top: Color::hex(0xF79A6C), bottom: Color::hex(0xC0533B), ink: Color::WHITE, background: false },
];

fn main() -> ExitCode {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask lives in the workspace").to_path_buf();
    neo_xtask::main(Project { root, apps: APPS, repository: env!("CARGO_PKG_REPOSITORY") })
}
