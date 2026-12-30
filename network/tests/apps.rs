//! What Windows says about running programs.

#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, fs};

use doorman_network::windows::{Program, wide};
use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;

/// Otherwise, no rule for an app would hold when something starts it as `C:\PROGRA~1\…`.
#[test]
fn a_program_has_its_full_name_however_it_starts() {
    let folder = fs::canonicalize(env::temp_dir()).unwrap().join("Doorman with a long name");
    fs::create_dir_all(&folder).unwrap();
    let program = folder.join("some program.exe");
    fs::copy(r"C:\Windows\System32\cmd.exe", &program).unwrap();
    let full = program.display().to_string().replace(r"\\?\", "");
    let short = short(&program);
    println!("{} is {}", short.display(), full);
    for start in [Path::new(&full), &short] {
        // It waits for a command until this test lets it go.
        let mut running = Command::new(start).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        let path = Program::of(running.id()).unwrap().path;
        drop(running.stdin.take());
        running.wait().unwrap();
        assert_eq!(path, full);
    }
    fs::remove_dir_all(folder).unwrap();
}

fn short(path: &Path) -> PathBuf {
    let (path, mut name) = (wide(&path.display().to_string()), [0; 1024]);
    // SAFETY: the path ends with a 0, and the buffer is as long as it says.
    let length = unsafe { GetShortPathNameW(path.as_ptr(), name.as_mut_ptr(), name.len() as u32) } as usize;
    String::from_utf16_lossy(&name[..length]).replace(r"\\?\", "").into()
}
