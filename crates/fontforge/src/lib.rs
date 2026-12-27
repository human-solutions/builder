use std::process::Command;

use builder_command::FontForgeCmd;
use camino_fs::*;
use common::site_fs::{SiteFile, write_file_to_site};
use common::{Timer, log_command, log_operation, log_trace};

pub fn run(cmd: &mut FontForgeCmd) {
    let _timer = Timer::new("FONTFORGE processing");
    let sfd_file = Utf8Path::new(&cmd.font_file);
    let sum_file = sfd_file.with_extension("hash");
    let name = sfd_file.file_stem().unwrap();

    log_command!("FONTFORGE", "Processing font file: {}", sfd_file);
    log_operation!("FONTFORGE", "Output destinations: {}", cmd.output.len());

    if !sfd_file.exists() {
        panic!("Font file not found: {:?}", sfd_file);
    }

    let sfd_dir = sfd_file.parent().unwrap();
    let woff2_path = sfd_file.with_extension("woff2");

    let expected = sum_file.read_string().unwrap_or_default();
    let generate_woff2 = expected.trim() != font_hashes(sfd_file, &woff2_path);
    log_operation!("FONTFORGE", "Font needs generation: {}", generate_woff2);

    if generate_woff2 && cmd.verify_only {
        panic!("{name}.woff2 was not generated from the current {sfd_file}, regenerate the font");
    }

    if generate_woff2 {
        generate_woff2_otf(sfd_dir, name);

        log_trace!("FONTFORGE", "Writing hash to: {}", sum_file);
        sum_file.write(font_hashes(sfd_file, &woff2_path)).unwrap();

        let otf_file = sfd_dir.join(name).with_extension("otf");

        // copy otf file to font directory (only macos)
        if cfg!(target_os = "macos") {
            log_operation!(
                "FONTFORGE",
                "Installing font to macOS system (target_os=macos)"
            );
            macos_install_font(&otf_file, name);
        }
        log_trace!("FONTFORGE", "Removing temporary OTF file: {}", otf_file);
        otf_file.rm().unwrap();
    } else {
        log_command!("FONTFORGE", "No changes detected, skipping generation");
    }

    let woff2_filename = format!("{name}.woff2");
    let bytes = woff2_path.read_bytes().unwrap();

    log_operation!(
        "FONTFORGE",
        "Writing WOFF2 output: {} ({} bytes)",
        woff2_filename,
        bytes.len()
    );
    let site_file = SiteFile::new(name, "woff2");
    write_file_to_site(&site_file, &bytes, &mut cmd.output);
}

/// The hashes of both files, to detect when only one of them has been updated
fn font_hashes(sfd: &Utf8Path, woff2: &Utf8Path) -> String {
    let hash = |file: &Utf8Path| seahash::hash(&file.read_bytes().unwrap_or_default());
    format!("{:x} {:x}", hash(sfd), hash(woff2))
}

fn generate_woff2_otf(sfd_dir: &Utf8Path, name: &str) {
    let ff = format!("Open('{name}.sfd'); Generate('{name}.woff2'); Generate('{name}.otf')");

    log_operation!(
        "FONTFORGE",
        "Generating {}.woff2 and {}.otf from {}.sfd",
        name,
        name,
        name
    );
    log_trace!("FONTFORGE", "FontForge command: {}", ff);

    let cmd = Command::new("fontforge")
        .args(["-lang=ff", "-c", &ff])
        .current_dir(sfd_dir)
        .status()
        .unwrap();

    if !cmd.success() {
        panic!("FontForge command failed")
    }

    log_operation!("FONTFORGE", "FontForge generation completed successfully");
}

fn macos_install_font(otf_file: &Utf8Path, name: &str) {
    let home = std::env::var("HOME").unwrap();
    let dest = Utf8Path::new(&home)
        .join("Library/Fonts")
        .join(name)
        .with_extension("otf");

    log_trace!("FONTFORGE", "Installing font: {} -> {}", otf_file, dest);
    otf_file.cp(&dest).unwrap();
    log_operation!("FONTFORGE", "Font installed to macOS Library/Fonts");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A font whose hash file matches, with the output going nowhere
    fn verify_after(change: impl Fn(&Utf8Path)) {
        let dir = tempfile::tempdir().unwrap();
        let sfd = Utf8PathBuf::from_path(dir.path())
            .unwrap()
            .join("icons.sfd");
        let woff2 = sfd.with_extension("woff2");
        sfd.write("source").unwrap();
        woff2.write("generated").unwrap();
        sfd.with_extension("hash")
            .write(font_hashes(&sfd, &woff2))
            .unwrap();
        change(&sfd);
        run(&mut FontForgeCmd::new(sfd).verify_only(true));
    }

    #[test]
    fn verify_only_accepts_a_current_font() {
        verify_after(|_| {});
    }

    #[test]
    #[should_panic(expected = "regenerate the font")]
    fn verify_only_rejects_a_changed_source() {
        verify_after(|sfd| sfd.write("changed").unwrap());
    }

    #[test]
    #[should_panic(expected = "regenerate the font")]
    fn verify_only_rejects_an_outdated_woff2() {
        verify_after(|sfd| sfd.with_extension("woff2").write("old").unwrap());
    }
}
