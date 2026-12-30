//! What Windows keeps for the current user in its registry.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_ENUMERATE_SUB_KEYS, REG_ROUTINE_FLAGS, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey,
    RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
};
use windows::core::{HSTRING, PWSTR};

pub fn number(place: &str, name: &str) -> Option<u32> {
    let mut number = [0u32];
    read(place, name, RRF_RT_REG_DWORD, &mut number).map(|_| number[0])
}

pub fn text(place: &str, name: &str) -> Option<String> {
    let mut letters = [0u16; 1024];
    let length = read(place, name, RRF_RT_REG_SZ, &mut letters)?;
    Some(String::from_utf16_lossy(&letters[..length.saturating_sub(1)])) // without the 0 at the end
}

/// Returns how much of the buffer Windows has filled. None if there is no such value.
fn read<T>(place: &str, name: &str, kind: REG_ROUTINE_FLAGS, buffer: &mut [T]) -> Option<usize> {
    let (place, name) = (HSTRING::from(place), HSTRING::from(name));
    let mut size = size_of_val(buffer) as u32;
    let data = Some(buffer.as_mut_ptr().cast());
    // SAFETY: the texts outlive the call, and the buffer has the stated size.
    let result = unsafe { RegGetValueW(HKEY_CURRENT_USER, &place, &name, kind, None, data, Some(&mut size)) };
    (result == ERROR_SUCCESS).then_some(size as usize / size_of::<T>())
}

/// The places within this one.
pub fn places(place: &str) -> Vec<String> {
    const LONGEST_NAME: usize = 256;
    let (mut key, mut places) = (HKEY::default(), Vec::new());
    // SAFETY: the text outlives the call, and each buffer has the stated size. The key is closed once.
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(place), None, KEY_ENUMERATE_SUB_KEYS, &mut key).is_err() {
            return places;
        }
        for index in 0.. {
            let (mut name, mut length) = ([0u16; LONGEST_NAME], LONGEST_NAME as u32);
            let buffer = Some(PWSTR(name.as_mut_ptr()));
            if RegEnumKeyExW(key, index, buffer, &mut length, None, None, None, None).is_err() {
                break;
            }
            places.push(format!(r"{place}\{}", String::from_utf16_lossy(&name[..length as usize])));
        }
        let _ = RegCloseKey(key);
    }
    places
}
