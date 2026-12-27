use builder_command::UniffiCmd;
use camino_fs::*;
use common::{Timer, log_command, log_operation, log_trace};
use uniffi_bindgen::{
    BindgenLoader, BindgenPaths, BindgenPathsLayer, GlobalConfig,
    bindings::{GenerateOptions, TargetLanguage, generate_with_bindgen_paths},
    guess_crate_root,
};

/// The bindings only work with a library that uses the same version
const UNIFFI_VERSION: &str = "0.33";

pub fn run(cmd: &UniffiCmd) {
    let _timer = Timer::new("UNIFFI processing");
    log_command!("UNIFFI", "Processing library: {}", cmd.library_name);
    log_operation!("UNIFFI", "UDL file: {}", cmd.udl_file);
    log_operation!("UNIFFI", "Output directory: {}", cmd.out_dir);
    log_operation!("UNIFFI", "Kotlin: {}, Swift: {}", cmd.kotlin, cmd.swift);

    let udl_copy = cmd.out_dir.join(cmd.udl_file.file_name().unwrap());
    let cli_copy = cmd.out_dir.join("self.json");
    let conf_copy = cmd.out_dir.join("uniffi.toml");
    // another builder version can generate other bindings
    let cli = serde_json::to_string(&(env!("CARGO_PKG_VERSION"), cmd)).unwrap();

    log_trace!(
        "UNIFFI",
        "Checking cache files: udl={}, cli={}, config={}",
        udl_copy,
        cli_copy,
        conf_copy
    );

    if udl_copy.exists() && cli_copy.exists() {
        let udl_ref_bytes = udl_copy.read_bytes().unwrap();
        let udl_src_bytes = cmd.udl_file.read_bytes().unwrap();
        let is_udl_same = udl_ref_bytes == udl_src_bytes;

        let is_cli_same = cli_copy.read_string().unwrap() == cli;

        // Check if config file content changed
        let is_config_same = match (conf_copy.exists(), &cmd.config_file) {
            (false, None) => true,
            (true, None) | (false, Some(_)) => false,
            (true, Some(current)) => {
                conf_copy.read_bytes().unwrap() == current.read_bytes().unwrap()
            }
        };

        match (is_udl_same, is_cli_same, is_config_same) {
            (true, true, true) => {
                log_command!("UNIFFI", "No changes detected, skipping generation");
                return;
            }
            (false, _, _) => {
                log_operation!("UNIFFI", "UDL file changed, regenerating bindings");
            }
            (_, false, _) => {
                log_operation!(
                    "UNIFFI",
                    "CLI parameters or builder version changed, regenerating bindings"
                );
            }
            (_, _, false) => {
                log_operation!(
                    "UNIFFI",
                    "Configuration file changed, regenerating bindings"
                );
            }
        }
    } else {
        log_operation!("UNIFFI", "First time processing, setting up cache files");
    }

    log_operation!("UNIFFI", "Setting up output directory and cache files");
    cmd.out_dir.mkdirs().unwrap();
    cmd.udl_file.cp(&udl_copy).unwrap();
    if let Some(config_file) = &cmd.config_file {
        log_trace!("UNIFFI", "Copying config file: {}", config_file);
        config_file.cp(&conf_copy).unwrap();
    }
    // written again when done, as the next run is skipped if it exists
    cli_copy.rm().unwrap();

    check_uniffi_version(&cmd.udl_file);
    check_config(cmd);
    check_single_crate(cmd);
    if cmd.kotlin {
        log_operation!(
            "UNIFFI",
            "Generating Kotlin bindings for library: {}",
            cmd.library_name
        );
        generate_bindings(cmd, TargetLanguage::Kotlin, cmd.config_file.as_ref(), true);
        log_operation!("UNIFFI", "Kotlin bindings generation completed");
    }
    if cmd.swift {
        log_operation!(
            "UNIFFI",
            "Generating Swift bindings for library: {}",
            cmd.library_name
        );
        generate_bindings(cmd, TargetLanguage::Swift, None, false);
        log_operation!("UNIFFI", "Fixing Swift modulemap file");
        fix_modulemap_file(&cmd.out_dir);
        log_operation!("UNIFFI", "Swift bindings generation completed");
    }
    cli_copy.write(cli).unwrap();
}

/// The files in the command, instead of those that uniffi would search for
struct CmdPaths {
    library_name: String,
    udl_file: Utf8PathBuf,
    config_file: Utf8PathBuf,
}

impl BindgenPathsLayer for CmdPaths {
    fn get_config_path(&self, crate_name: &str) -> Option<Utf8PathBuf> {
        (crate_name == self.library_name).then(|| self.config_file.clone())
    }

    fn get_udl_path(&self, crate_name: &str, _udl_name: &str) -> Option<Utf8PathBuf> {
        (crate_name == self.library_name).then(|| self.udl_file.clone())
    }
}

fn bindgen_paths(cmd: &UniffiCmd, config_file: Option<&Utf8PathBuf>) -> BindgenPaths {
    let crate_root = guess_crate_root(&cmd.udl_file).unwrap();
    let mut paths = BindgenPaths::default();
    paths.add_layer(CmdPaths {
        library_name: cmd.library_name.clone(),
        udl_file: cmd.udl_file.clone(),
        config_file: config_file
            .cloned()
            .unwrap_or_else(|| crate_root.join("uniffi.toml")),
    });
    paths
}

/// Otherwise the app fails when it loads the library
fn check_uniffi_version(udl_file: &Utf8Path) {
    let crate_root = guess_crate_root(udl_file).unwrap();
    let crate_root = crate_root.canonicalize_utf8().unwrap();
    let lock_file = crate_root
        .ancestors()
        .map(|dir| dir.join("Cargo.lock"))
        .find(|file| file.exists())
        .unwrap_or_else(|| panic!("No Cargo.lock found for {crate_root}"));

    let versions = uniffi_versions(&lock_file.read_string().unwrap());
    let expected = format!("{UNIFFI_VERSION}.");
    if !versions
        .iter()
        .any(|version| version.starts_with(&expected))
    {
        panic!("This builder needs uniffi {UNIFFI_VERSION}, but {lock_file} has {versions:?}");
    }
}

fn uniffi_versions(lock_file: &str) -> Vec<String> {
    let lines = lock_file.lines().collect::<Vec<_>>();
    lines
        .windows(2)
        .filter(|lines| lines[0] == r#"name = "uniffi""#)
        .filter_map(|lines| lines[1].strip_prefix("version = "))
        .map(|version| version.trim_matches('"').to_string())
        .collect()
}

/// uniffi ignores settings that it doesn't know
fn check_config(cmd: &UniffiCmd) {
    let crate_config = guess_crate_root(&cmd.udl_file).unwrap().join("uniffi.toml");
    let config = cmd.config_file.as_ref().unwrap_or(&crate_config);
    if config.exists()
        && config
            .read_string()
            .unwrap()
            .contains("disable_java_cleaner")
    {
        panic!("Use java_8_compatible instead of disable_java_cleaner in {config}");
    }
}

/// The bindings of other crates would be missing
fn check_single_crate(cmd: &UniffiCmd) {
    let loader = BindgenLoader::new(bindgen_paths(cmd, None), GlobalConfig::default());
    let metadata = loader
        .load_metadata(&cmd.built_lib_file)
        .unwrap_or_else(|e| {
            panic!("{e:#}. The library must not be stripped, as uniffi reads its symbols")
        });
    for (crate_name, group) in metadata {
        if crate_name != cmd.library_name && !group.items.is_empty() {
            panic!("Only one crate can use uniffi, but {crate_name} does too");
        }
    }
}

fn generate_bindings(
    cmd: &UniffiCmd,
    language: TargetLanguage,
    config_file: Option<&Utf8PathBuf>,
    format: bool,
) {
    let options = GenerateOptions {
        languages: vec![language],
        source: cmd.built_lib_file.clone(),
        out_dir: cmd.out_dir.clone(),
        format,
        crate_filter: Some(cmd.library_name.clone()),
        ..Default::default()
    };
    generate_with_bindgen_paths(options, bindgen_paths(cmd, config_file)).unwrap();
}

/// the generated module file starts with "module " but it should be "framework module "
fn fix_modulemap_file(out_dir: &Utf8Path) {
    let modulemap_file = out_dir
        .ls()
        .files()
        .find(|f| f.extension() == Some("modulemap"))
        .unwrap();

    log_trace!("UNIFFI", "Found modulemap file: {}", modulemap_file);

    let modulemap = modulemap_file.read_string().unwrap();

    if !modulemap.starts_with("module ") {
        panic!("modulemap file does not start with 'module '")
    }

    let mut new_modulemap = String::with_capacity(modulemap.len() + 10);
    new_modulemap.push_str("framework ");
    new_modulemap.push_str(&modulemap);

    modulemap_file.write(new_modulemap.as_bytes()).unwrap();
    log_trace!("UNIFFI", "Fixed modulemap file: added 'framework' prefix");
}

#[test]
fn reads_uniffi_versions() {
    let lock_file = std::fs::read_to_string("../../Cargo.lock").unwrap();
    let bindgen = lock_file.replace("uniffi_bindgen", "uniffi");
    assert!(uniffi_versions(&lock_file).is_empty());
    // the constant has to be the version that builder uses
    assert!(uniffi_versions(&bindgen)[0].starts_with(&format!("{UNIFFI_VERSION}.")));
}
