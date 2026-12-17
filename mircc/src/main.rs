mod api_report;
mod cli;
mod native_profile;

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    cli::run()
}

pub(crate) fn write_output_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        return Err(format!("failed to create {}: {err}", parent.display()));
    }
    std::fs::write(path, bytes).map_err(|err| format!("failed to write {}: {err}", path.display()))
}
