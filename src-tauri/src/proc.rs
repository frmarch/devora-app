use std::process::Command;

/// A Command that never flashes a console window on Windows.
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

/// Kills a process and its whole tree (Apache spawns a worker child).
pub fn kill_tree(pid: u32) {
    let _ = command("taskkill").args(["/F", "/T", "/PID", &pid.to_string()]).status();
}
