//! Reads who has signed a program, the way that Windows does it itself.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::mem;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};

use doorman::{Check, Signer, Unverified};
use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::Cryptography::Catalog::{
    CATALOG_INFO, CryptCATAdminAcquireContext2, CryptCATAdminCalcHashFromFileHandle2, CryptCATAdminEnumCatalogFromHash,
    CryptCATAdminReleaseCatalogContext, CryptCATAdminReleaseContext, CryptCATCatalogInfoFromContext,
};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_SHA256_ALGORITHM, CERT_CONTEXT, CERT_NAME_ATTR_TYPE, CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW,
};
use windows_sys::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_CATALOG_INFO, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
    WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_CATALOG, WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE,
    WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain,
    WTHelperProvDataFromStateData, WinVerifyTrust,
};
use windows_sys::core::PCSTR;

/// A file with a new size or time is another program.
type Version = (String, u64, SystemTime);

struct Known {
    signer: Signer,
    /// The signature of the same file never changes, but an invalid one can be repaired.
    until: Option<Instant>,
}

/// Who has signed programs that ran before. To check a large one can take seconds.
static KNOWN: LazyLock<Mutex<HashMap<Version, Known>>> = LazyLock::new(Mutex::default);

const TIME_TO_REPAIR: Duration = Duration::from_secs(10 * 60);

pub fn signer(program: &str) -> Signer {
    let version = match version(program) {
        Ok(version) => version,
        Err(error) => return unavailable(Check::File, &error).into(),
    };
    if let Some(Known { signer, until }) = KNOWN.lock().unwrap().get(&version)
        && until.is_none_or(|end| Instant::now() < end)
    {
        return signer.clone();
    }
    let signer = check(program);
    if signer.is_conclusive() {
        let until = (!signer.is_verified()).then(|| Instant::now() + TIME_TO_REPAIR);
        KNOWN.lock().unwrap().insert(version, Known { signer: signer.clone(), until });
    }
    signer
}

fn version(program: &str) -> io::Result<Version> {
    let file = fs::metadata(program)?;
    Ok((program.to_lowercase(), file.len(), file.modified()?))
}

fn check(program: &str) -> Signer {
    if let Some(signer) = from_store(Path::new(program)) {
        return signer;
    }
    let file = match File::open(program) {
        Ok(file) => file,
        Err(error) => return unavailable(Check::File, &error).into(),
    };
    let result = own_signature(program, &file).or_else(|reason| match reason {
        // Most of Windows' own programs are in a catalog, which is signed for all of them.
        Unverified::Unsigned => in_catalog(program, &file).unwrap_or(Err(reason)),
        _ => Err(reason),
    });
    result.unwrap_or_else(Signer::from)
}

/// Windows has checked an app from the Store when it came, and nobody can change its files. Its folder ends with a number that
/// belongs to the publisher, and a file in it has the name.
fn from_store(program: &Path) -> Option<Signer> {
    const APPS: &str = r"C:\Program Files\WindowsApps";
    let folder = program
        .ancestors()
        .find(|folder| folder.parent().is_some_and(|it| it.as_os_str().eq_ignore_ascii_case(APPS)))?;
    let publisher = folder.file_name()?.to_str()?.rsplit_once('_')?.1.to_uppercase();
    let manifest = fs::read_to_string(folder.join("AppxManifest.xml")).unwrap_or_default();
    let (_, name) = manifest.split_once("<PublisherDisplayName>").unwrap_or_default();
    let name = name.split('<').next().filter(|name| !name.is_empty() && !name.starts_with("ms-resource:"));
    let is_right = publisher.len() == 13 && publisher.chars().all(|letter| letter.is_ascii_alphanumeric());
    is_right.then(|| Signer::Developer { name: name.unwrap_or("Microsoft Store").trim().to_string(), team: publisher })
}

fn own_signature(program: &str, file: &File) -> Result<Signer, Unverified> {
    let name = wide(program);
    // SAFETY: all zeros are valid.
    let mut information: WINTRUST_FILE_INFO = unsafe { mem::zeroed() };
    information.cbStruct = size_of::<WINTRUST_FILE_INFO>() as u32;
    information.pcwszFilePath = name.as_ptr();
    information.hFile = file.as_raw_handle();
    verify(WTD_CHOICE_FILE, WINTRUST_DATA_0 { pFile: &mut information })
}

/// None if no catalog has the program.
fn in_catalog(program: &str, file: &File) -> Option<Result<Signer, Unverified>> {
    let catalogs = Catalogs::open()?;
    let mut hash = catalogs.hash(file.as_raw_handle())?;
    let catalog = catalogs.find(&hash)?;
    let (name, tag) = (wide(program), hash.iter().map(|byte| format!("{byte:02X}")).collect::<String>());
    let tag = wide(&tag);
    // SAFETY: all zeros are valid.
    let mut information: WINTRUST_CATALOG_INFO = unsafe { mem::zeroed() };
    information.cbStruct = size_of::<WINTRUST_CATALOG_INFO>() as u32;
    information.pcwszCatalogFilePath = catalog.as_ptr();
    information.pcwszMemberTag = tag.as_ptr();
    information.pcwszMemberFilePath = name.as_ptr();
    information.hMemberFile = file.as_raw_handle();
    information.pbCalculatedFileHash = hash.as_mut_ptr();
    information.cbCalculatedFileHash = hash.len() as u32;
    information.hCatAdmin = catalogs.0;
    Some(verify(WTD_CHOICE_CATALOG, WINTRUST_DATA_0 { pCatalog: &mut information }))
}

/// Asks nobody on the internet, because Doorman has to answer soon.
fn verify(choice: u32, what: WINTRUST_DATA_0) -> Result<Signer, Unverified> {
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: all zeros are valid. What the data points to is there until the end, and Windows gets its memory back.
    unsafe {
        let mut data: WINTRUST_DATA = mem::zeroed();
        data.cbStruct = size_of::<WINTRUST_DATA>() as u32;
        data.dwUIChoice = WTD_UI_NONE;
        data.fdwRevocationChecks = WTD_REVOKE_NONE;
        data.dwUnionChoice = choice;
        data.Anonymous = what;
        data.dwStateAction = WTD_STATEACTION_VERIFY;
        data.dwProvFlags = WTD_CACHE_ONLY_URL_RETRIEVAL;
        let code = WinVerifyTrust(INVALID_HANDLE_VALUE, &mut action, (&raw mut data).cast());
        let signer = if code == 0 { publisher(data.hWVTStateData) } else { None };
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(INVALID_HANDLE_VALUE, &mut action, (&raw mut data).cast());
        match code {
            0 => signer.ok_or(Unverified::Unavailable { check: Check::Certificate, code }),
            code => Err(Unverified::because_of_windows(Check::Program, code)),
        }
    }
}

/// # Safety
/// It has to be the state of a check that has worked, and that isn't closed yet.
unsafe fn publisher(state: HANDLE) -> Option<Signer> {
    const ORGANIZATION: PCSTR = c"2.5.4.10".as_ptr().cast();
    const TOWN: PCSTR = c"2.5.4.7".as_ptr().cast();
    const STATE: PCSTR = c"2.5.4.8".as_ptr().cast();
    const COUNTRY: PCSTR = c"2.5.4.6".as_ptr().cast();
    // SAFETY: Windows keeps all of this until the state is closed, and gives null for what isn't there.
    unsafe {
        let data = WTHelperProvDataFromStateData(state);
        let signer = (!data.is_null()).then(|| WTHelperGetProvSignerFromChain(data, 0, 0, 0))?;
        let certificate = (!signer.is_null()).then(|| WTHelperGetProvCertFromChain(signer, 0))?.as_ref()?.pCert;
        let part = |part| name(certificate, CERT_NAME_ATTR_TYPE, part);
        let organization =
            part(ORGANIZATION).or_else(|| name(certificate, CERT_NAME_SIMPLE_DISPLAY_TYPE, ptr::null()))?;
        let place = [TOWN, STATE, COUNTRY].map(|it| part(it).unwrap_or_default());
        Some(Signer::publisher(&organization, place.each_ref().map(String::as_str)))
    }
}

/// # Safety
/// The certificate has to be there, and the part has to be a text that ends with a 0, or null.
unsafe fn name(certificate: *const CERT_CONTEXT, kind: u32, part: PCSTR) -> Option<String> {
    let mut text = [0u16; 512];
    // SAFETY: the buffer has the stated length, and the caller guarantees the rest.
    let length = unsafe { CertGetNameStringW(certificate, kind, 0, part.cast(), text.as_mut_ptr(), text.len() as u32) };
    let name = String::from_utf16_lossy(&text[..(length as usize).saturating_sub(1)]);
    (!name.trim().is_empty()).then_some(name)
}

/// Windows' lists of signed files.
struct Catalogs(isize);

impl Catalogs {
    fn open() -> Option<Self> {
        let mut catalogs = 0;
        // SAFETY: Windows fills the handle.
        let result = unsafe {
            CryptCATAdminAcquireContext2(&mut catalogs, ptr::null(), BCRYPT_SHA256_ALGORITHM, ptr::null(), 0)
        };
        (result != 0).then_some(Self(catalogs))
    }

    fn hash(&self, file: HANDLE) -> Option<Vec<u8>> {
        let mut hash = vec![0; 64];
        let mut length = hash.len() as u32;
        // SAFETY: the buffer has the stated length, and the file is open.
        let result = unsafe { CryptCATAdminCalcHashFromFileHandle2(self.0, file, &mut length, hash.as_mut_ptr(), 0) };
        hash.truncate(length as usize);
        (result != 0).then_some(hash)
    }

    /// The path of the first catalog that has such a file. It ends with a 0.
    fn find(&self, hash: &[u8]) -> Option<Vec<u16>> {
        // SAFETY: the buffer has the stated length, all zeros are valid in the result, and the catalog goes back once.
        unsafe {
            let catalog =
                CryptCATAdminEnumCatalogFromHash(self.0, hash.as_ptr(), hash.len() as u32, 0, ptr::null_mut());
            if catalog == 0 {
                return None;
            }
            let mut information: CATALOG_INFO = mem::zeroed();
            information.cbStruct = size_of::<CATALOG_INFO>() as u32;
            let result = CryptCATCatalogInfoFromContext(catalog, &mut information, 0);
            CryptCATAdminReleaseCatalogContext(self.0, catalog, 0);
            (result != 0).then(|| information.wszCatalogFile.to_vec())
        }
    }
}

impl Drop for Catalogs {
    fn drop(&mut self) {
        // SAFETY: the handle is open, and is closed once.
        unsafe { CryptCATAdminReleaseContext(self.0, 0) };
    }
}

fn unavailable(check: Check, error: &io::Error) -> Unverified {
    Unverified::Unavailable { check, code: error.raw_os_error().unwrap_or_default() }
}

fn wide(text: &str) -> Vec<u16> {
    OsStr::new(text).encode_wide().chain([0]).collect()
}
