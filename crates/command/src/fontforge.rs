use camino_fs::Utf8PathBuf;
use serde::{Deserialize, Serialize};

use crate::Output;

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FontForgeCmd {
    /// Input sfd file path
    pub font_file: Utf8PathBuf,

    pub output: Vec<Output>,

    /// Fail instead of running FontForge when the generated font is out of date
    #[serde(default)]
    pub verify_only: bool,
}

impl FontForgeCmd {
    pub fn new<F: Into<Utf8PathBuf>>(font_file: F) -> Self {
        Self {
            font_file: font_file.into(),
            output: Vec::new(),
            verify_only: false,
        }
    }

    /// Use the already generated woff2 and fail if it doesn't match the font
    /// file, so that builds neither need FontForge nor write to the sources.
    pub fn verify_only(mut self, verify_only: bool) -> Self {
        self.verify_only = verify_only;
        self
    }

    pub fn add_output(mut self, output: Output) -> Self {
        self.output.push(output);
        self
    }

    pub fn output(mut self, it: impl IntoIterator<Item = Output>) -> Self {
        self.output.extend(it);
        self
    }
}
