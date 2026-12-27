use core::panic;
use std::env;

use builder_command::{BuilderCmd, Cmd};
use camino_fs::*;
use common::{LOG_LEVEL, RELEASE, setup_logging};
use common::{asset_code_generation, site_fs};

fn main() {
    let Some(arg) = env::args().nth(1) else {
        eprintln!("Usage: builder <config.yaml> | -V");
        std::process::exit(2);
    };

    if arg == "-V" {
        println!("builder {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    let file = Utf8Path::new(&arg);
    if !file.is_file() {
        panic!("File not found: {:?}", file);
    }
    let content = file.read_string().unwrap();
    check_library_version(&content);
    let builder: BuilderCmd = serde_yaml::from_str(&content).unwrap();

    RELEASE.set(builder.release).unwrap();

    setup_logging(builder.log_level, builder.log_destination.clone());
    LOG_LEVEL.set(builder.log_level).unwrap();

    run(builder);
}

/// Checked before parsing the commands, since their format can differ between versions
fn check_library_version(config: &str) {
    let config: serde_yaml::Value = serde_yaml::from_str(config).unwrap();
    let library = config["version"].as_str().unwrap_or("older than 0.1.29");
    let binary = env!("CARGO_PKG_VERSION");
    assert!(
        library == binary,
        "Builder version mismatch: the binary is {binary} but the builder-command library is {library}"
    );
}

#[test]
#[should_panic(expected = "library is older than 0.1.29")]
fn config_from_old_library_is_rejected() {
    check_library_version("log_level: Normal");
}

pub fn run(mut builder: BuilderCmd) {
    for cmd in &mut builder.cmds {
        match cmd {
            Cmd::Uniffi(cmd) => builder_uniffi::run(cmd),
            Cmd::Sass(cmd) => builder_sass::run(cmd),
            Cmd::Localized(cmd) => builder_localized::run(cmd),
            Cmd::FontForge(cmd) => builder_fontforge::run(cmd),
            Cmd::Assemble(cmd) => builder_assemble::run(cmd),
            Cmd::Wasm(cmd) => builder_wasm::run(cmd),
            Cmd::Copy(cmd) => builder_copy::run(cmd),
            Cmd::SwiftPackage(cmd) => builder_swift_package::run(cmd),
        }
    }

    // Finalize hash output files after all commands have completed
    site_fs::finalize_hash_outputs().expect("Failed to write hash output files");

    // Finalize asset code generation after all commands have completed
    asset_code_generation::finalize_asset_code_outputs().expect("Failed to write asset code files");
}
