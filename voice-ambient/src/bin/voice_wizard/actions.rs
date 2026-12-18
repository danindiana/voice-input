use std::os::unix::process::CommandExt;
use std::process::Command;

use arboard::Clipboard;
use voice_ambient::clipboard;
use voice_ambient::terminal::restore_terminal;
use voice_ambient::text;

use crate::command::{assemble_command, build_command_spec};
use crate::state::{App, LaunchStatus};

pub(crate) fn do_copy(app: &mut App, clip_holder: &mut Option<Clipboard>) {
    let cmd = assemble_command(app);
    match clipboard::copy_text(&cmd, Some(clip_holder)) {
        Ok(_) => {
            app.launch_status = Some(LaunchStatus::Ok("Copied to clipboard!".to_string()));
        }
        Err(e) => {
            app.launch_status = Some(LaunchStatus::Err(format!("Clipboard error: {e}")));
        }
    }
}

/// Pre-checks that the target binary is executable before restoring the terminal;
/// if missing, surfaces an error inside the wizard instead of tearing down the TUI.
/// Otherwise restores the terminal and replaces this process directly via `exec`.
pub(crate) fn do_launch(app: &mut App) {
    let home = text::home_dir();
    let spec = build_command_spec(app, home.as_deref());
    let Some(program) = spec.resolved_program() else {
        app.launch_status = Some(LaunchStatus::Err(format!(
            "Launch failed: '{}' not found in PATH or beside voice-wizard",
            spec.program
        )));
        return;
    };

    // Restore terminal before exec so the launched program has a clean TTY.
    restore_terminal();

    let err = Command::new(&program).args(&spec.args).exec();
    eprintln!("launch failed ({}): {}", program.display(), err);
    std::process::exit(1);
}
