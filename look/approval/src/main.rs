//! An experiment. `look ask <token> <flags> <text>` runs as SYSTEM. It starts `look prompt …` on the desktop of the person who is
//! logged in, and checks the answer. The token says who that is: system, user, linked or high.
#![cfg(windows)]

use std::ffi::c_void;
use std::fs::File;
use std::io::Write;
use std::mem::{size_of, zeroed};
use std::process::exit;
use std::ptr::{null, null_mut};
use std::{env, io, slice};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Authentication::Identity::*;
use windows_sys::Win32::Security::Credentials::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::ReadFile;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::RemoteDesktop::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::core::BOOL;

/// On the screen, and in a file next to this program.
macro_rules! say {
    ($($part:tt)*) => {{
        let text = format!($($part)*);
        println!("{text}");
        let file = env::current_exe().unwrap().with_file_name("ask.txt");
        let _ = writeln!(File::options().create(true).append(true).open(file).unwrap(), "{text}");
    }};
}

fn main() {
    let words: Vec<String> = env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words[..] {
        ["ask", token, flags, error, text] => ask(token, flags, error, text),
        ["prompt", flags, error, text] => {
            prompt(u32::from_str_radix(flags, 16).unwrap(), error.parse().unwrap(), &text.replace("|", "\n"))
        }
        ["who"] => unsafe {
            let mut token = null_mut();
            OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut token);
            describe(token);
        },
        _ => println!("ask <token> <flags> <text>"),
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn prompt(flags: u32, error: u32, text: &str) {
    let (caption, text) = (wide("Doorman"), wide(text));
    let info = CREDUI_INFOW {
        cbSize: size_of::<CREDUI_INFOW>() as u32,
        hwndParent: null_mut(),
        pszMessageText: text.as_ptr(),
        pszCaptionText: caption.as_ptr(),
        hbmBanner: null_mut(),
    };
    let (mut package, mut blob, mut length) = (0, null_mut(), 0);
    unsafe {
        let result = CredUIPromptForWindowsCredentialsW(
            &info, error, &mut package, null(), 0, &mut blob, &mut length, null_mut(), flags,
        );
        if result != 0 {
            println!("error {result}");
            exit(1);
        }
        let bytes = slice::from_raw_parts(blob.cast::<u8>(), length as usize);
        let letters: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        println!("answer {package} {letters}");
        CoTaskMemFree(blob);
    }
}

fn check(what: &str, result: BOOL) {
    if result == 0 {
        say!("{what}: {}", io::Error::last_os_error());
        exit(2);
    }
}

fn token_for(kind: &str, session: u32) -> HANDLE {
    unsafe {
        let (mut token, mut primary) = (null_mut(), null_mut());
        if kind == "system" {
            check("own token", OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut token));
        } else {
            check("token of the user", WTSQueryUserToken(session, &mut token));
        }
        if kind == "linked" {
            let (mut linked, mut length) = (TOKEN_LINKED_TOKEN { LinkedToken: null_mut() }, 0);
            let size = size_of::<TOKEN_LINKED_TOKEN>() as u32;
            check("linked token", GetTokenInformation(token, TokenLinkedToken, (&raw mut linked).cast(), size, &mut length));
            token = linked.LinkedToken;
        }
        check("copy", DuplicateTokenEx(token, TOKEN_ALL_ACCESS, null(), SecurityImpersonation, TokenPrimary, &mut primary));
        if kind == "system" {
            check("session", SetTokenInformation(primary, TokenSessionId, (&raw const session).cast(), 4));
        }
        if kind == "high" {
            let mut sid = [0u8; 68];
            let mut size = sid.len() as u32;
            check("sid", CreateWellKnownSid(WinHighLabelSid, null_mut(), sid.as_mut_ptr().cast(), &mut size));
            let label = TOKEN_MANDATORY_LABEL {
                Label: SID_AND_ATTRIBUTES { Sid: sid.as_mut_ptr().cast(), Attributes: 0x20 },
            };
            let length = size_of::<TOKEN_MANDATORY_LABEL>() as u32 + size;
            check("integrity", SetTokenInformation(primary, TokenIntegrityLevel, (&raw const label).cast(), length));
        }
        primary
    }
}

fn ask(kind: &str, flags: &str, error: &str, text: &str) {
    unsafe {
        let session = WTSGetActiveConsoleSessionId();
        say!("session {session}");
        let token = token_for(kind, session);
        describe(token);
        let attributes =
            SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: null_mut(), bInheritHandle: 1 };
        let (mut read, mut write) = (null_mut(), null_mut());
        check("pipe", CreatePipe(&mut read, &mut write, &attributes, 0));
        check("own end", SetHandleInformation(read, HANDLE_FLAG_INHERIT, 0));
        let mut start: STARTUPINFOW = zeroed();
        let mut desktop = wide(r"winsta0\default");
        start.cb = size_of::<STARTUPINFOW>() as u32;
        start.lpDesktop = desktop.as_mut_ptr();
        start.dwFlags = STARTF_USESTDHANDLES;
        (start.hStdOutput, start.hStdError) = (write, write);
        let program = env::current_exe().unwrap();
        let mut line = wide(&format!("\"{}\" prompt {flags} {error} \"{text}\"", program.display()));
        let mut process: PROCESS_INFORMATION = zeroed();
        let result = CreateProcessAsUserW(
            token, null(), line.as_mut_ptr(), null(), null(), 1, CREATE_NO_WINDOW, null(), null(), &start, &mut process,
        );
        check("start", result);
        say!("started {}", process.dwProcessId);
        CloseHandle(write);
        let (mut answer, mut buffer) = (Vec::new(), [0u8; 4096]);
        loop {
            let mut count = 0;
            if ReadFile(read, buffer.as_mut_ptr(), buffer.len() as u32, &mut count, null_mut()) == 0 || count == 0 {
                break;
            }
            answer.extend_from_slice(&buffer[..count as usize]);
        }
        WaitForSingleObject(process.hProcess, INFINITE);
        let mut code = 0;
        GetExitCodeProcess(process.hProcess, &mut code);
        let answer = String::from_utf8_lossy(&answer).into_owned();
        say!("exit code {code:#x}, {} letters: {}", answer.len(), answer.chars().take(70).collect::<String>());
        let Some((package, letters)) = answer.trim().strip_prefix("answer ").and_then(|answer| answer.split_once(' ')) else {
            return;
        };
        let bytes: Vec<u8> =
            (0..letters.len()).step_by(2).map(|at| u8::from_str_radix(&letters[at..at + 2], 16).unwrap()).collect();
        for (name, kind) in [("interactive", 2), ("network", 3), ("unlock", 7)] {
            log_on(name, SECURITY_LOGON_TYPE(kind), package.parse().unwrap(), &bytes);
        }
    }
}

fn log_on(name: &str, kind: SECURITY_LOGON_TYPE, package: u32, blob: &[u8]) {
    unsafe {
        let mut lsa = null_mut();
        let status = LsaConnectUntrusted(&mut lsa);
        if status != 0 {
            return say!("no connection: {status:#x}");
        }
        let mut own_name = *b"Doorman";
        let origin = LSA_STRING { Length: 7, MaximumLength: 7, Buffer: own_name.as_mut_ptr().cast() };
        let mut source: TOKEN_SOURCE = zeroed();
        source.SourceName = b"Doorman\0".map(|letter| letter as i8);
        AllocateLocallyUniqueId(&mut source.SourceIdentifier);
        let (mut profile, mut length, mut id, mut token) = (null_mut::<c_void>(), 0, zeroed(), null_mut());
        let (mut quotas, mut detail): (QUOTA_LIMITS, _) = (zeroed(), 0);
        let status = LsaLogonUser(
            lsa, &origin, kind, package, blob.as_ptr().cast(), blob.len() as u32, null(), &source, &mut profile, &mut length,
            &mut id, &mut token, &mut quotas, &mut detail,
        );
        say!("{name}: status {status:#x}, detail {detail:#x}, error {}", LsaNtStatusToWinError(status));
        if status == 0 {
            LsaFreeReturnBuffer(profile);
            describe(token);
            CloseHandle(token);
        }
        LsaDeregisterLogonProcess(lsa);
    }
}

unsafe fn about(token: HANDLE, class: TOKEN_INFORMATION_CLASS) -> Vec<u64> {
    unsafe {
        let mut length = 0;
        GetTokenInformation(token, class, null_mut(), 0, &mut length);
        let mut buffer = vec![0u64; length as usize / 8 + 1];
        if GetTokenInformation(token, class, buffer.as_mut_ptr().cast(), length, &mut length) == 0 { Vec::new() } else { buffer }
    }
}

fn describe(token: HANDLE) {
    unsafe {
        let user = about(token, TokenUser);
        let user = &*user.as_ptr().cast::<TOKEN_USER>();
        let (mut name, mut domain, mut lengths, mut kind) = ([0u16; 256], [0u16; 256], [256u32; 2], 0);
        LookupAccountSidW(
            null(), user.User.Sid, name.as_mut_ptr(), &mut lengths[0], domain.as_mut_ptr(), &mut lengths[1], &mut kind,
        );
        let text = |letters: &[u16]| String::from_utf16_lossy(letters.split(|&letter| letter == 0).next().unwrap());
        let mut administrators = [0u8; 68];
        let mut size = 68;
        CreateWellKnownSid(WinBuiltinAdministratorsSid, null_mut(), administrators.as_mut_ptr().cast(), &mut size);
        let groups = about(token, TokenGroups);
        let groups = &*groups.as_ptr().cast::<TOKEN_GROUPS>();
        let groups = slice::from_raw_parts(groups.Groups.as_ptr(), groups.GroupCount as usize);
        let is_same = |group: &&SID_AND_ATTRIBUTES| EqualSid(group.Sid, administrators.as_mut_ptr().cast()) != 0;
        let group = groups.iter().find(is_same).map(|group| format!("{:#x}", group.Attributes));
        let number = |class| about(token, class).first().map(|number| *number as u32);
        let label = about(token, TokenIntegrityLevel);
        let label = &*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>();
        let level = *GetSidSubAuthority(label.Label.Sid, 0);
        say!(
            "    {}\\{}, administrators: {group:?}, elevation type {:?}, elevated {:?}, integrity {level:#x}, session {:?}",
            text(&domain), text(&name), number(TokenElevationType), number(TokenElevation), number(TokenSessionId)
        );
    }
}
