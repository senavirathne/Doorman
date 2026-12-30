use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::files::delete;

/// Whether nothing may connect while Doorman can't check it, such as while a VPN keeps the connections of apps from it, or after
/// a crash. Else apps can connect then, except for those that are blocked as a whole. This is for the whole PC, and only Windows
/// needs it.
pub struct StrictMode;

impl StrictMode {
    /// Takes the path of the rules.
    pub fn is_on(rules: &Path) -> bool {
        file(rules).exists()
    }

    pub fn turn(rules: &Path, is_on: bool) -> io::Result<()> {
        if is_on { fs::write(file(rules), "on\n") } else { delete(&file(rules)) }
    }
}

fn file(rules: &Path) -> PathBuf {
    rules.with_extension("strict")
}
