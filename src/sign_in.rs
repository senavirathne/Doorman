use std::fmt;
use std::hint::black_box;

/// What someone has entered into the sign-in dialog of Windows, such as their password or PIN. Only Windows can read it. The
/// program with the dialog sends it to the firewall, which has Windows check it.
#[derive(Clone, PartialEq, Eq)]
pub struct SignIn {
    /// The number of the part of Windows that can check it.
    pub package: u32,
    pub credentials: Vec<u8>,
}

impl SignIn {
    /// On one line.
    pub fn encode(&self) -> String {
        let bytes: String = self.credentials.iter().map(|byte| format!("{byte:02x}")).collect();
        format!("sign-in {} {bytes}", self.package)
    }

    pub fn decode(line: &str) -> Option<Self> {
        let (package, bytes) = line.strip_prefix("sign-in ")?.split_once(' ')?;
        let (pairs, rest) = bytes.as_bytes().as_chunks::<2>();
        let byte = |pair: &[u8; 2]| u8::from_str_radix(str::from_utf8(pair).ok()?, 16).ok();
        let credentials = pairs.iter().map(byte).collect::<Option<_>>().filter(|_| rest.is_empty())?;
        Some(Self { package: package.parse().ok()?, credentials })
    }
}

/// Without what someone has entered.
impl fmt::Debug for SignIn {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.debug_struct("SignIn").field("package", &self.package).finish_non_exhaustive()
    }
}

/// It doesn't stay in the memory.
impl Drop for SignIn {
    fn drop(&mut self) {
        self.credentials.fill(0);
        black_box(&self.credentials);
    }
}
