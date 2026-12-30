//! Wintun: a network adapter whose packets a program gets, and into which it puts others.
//!
//! The adapter is there as long as the program has it open. Windows removes it when the program ends, whatever the reason.

use std::ffi::{CStr, c_void};
use std::io;
use std::mem;
use std::ops::{Deref, DerefMut};
use std::path::Path;
use std::ptr;
use std::slice;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_DEVICE_NOT_AVAILABLE, ERROR_HANDLE_EOF, ERROR_INF_IN_USE_BY_DEVICES, ERROR_NO_MORE_ITEMS,
    FreeLibrary, HANDLE, HMODULE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows_sys::core::GUID;

use super::wide;

const LONGEST_WAIT_FOR_ROOM: Duration = Duration::from_millis(10);
/// Windows needs a moment to take apart the last adapter after its program has ended.
const LONGEST_WAIT_FOR_ADAPTERS: Duration = Duration::from_secs(15);

type Handle = *mut c_void;

/// The functions of `wintun.h` that this needs.
struct Library {
    module: HMODULE,
    create_adapter: unsafe extern "system" fn(*const u16, *const u16, *const GUID) -> Handle,
    close_adapter: unsafe extern "system" fn(Handle),
    get_adapter_luid: unsafe extern "system" fn(Handle, *mut u64),
    get_running_driver_version: unsafe extern "system" fn() -> u32,
    delete_driver: unsafe extern "system" fn() -> i32,
    start_session: unsafe extern "system" fn(Handle, u32) -> Handle,
    end_session: unsafe extern "system" fn(Handle),
    get_read_wait_event: unsafe extern "system" fn(Handle) -> HANDLE,
    receive_packet: unsafe extern "system" fn(Handle, *mut u32) -> *mut u8,
    release_receive_packet: unsafe extern "system" fn(Handle, *const u8),
    allocate_send_packet: unsafe extern "system" fn(Handle, u32) -> *mut u8,
    send_packet: unsafe extern "system" fn(Handle, *const u8),
}

impl Library {
    fn load(path: &Path) -> io::Result<Self> {
        let name = wide(&path.to_string_lossy());
        // SAFETY: the name ends with a 0. The library is trusted, because only administrators can replace it.
        let module = unsafe { LoadLibraryExW(name.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the types are those in wintun.h.
        unsafe {
            Ok(Self {
                module,
                create_adapter: function(module, c"WintunCreateAdapter")?,
                close_adapter: function(module, c"WintunCloseAdapter")?,
                get_adapter_luid: function(module, c"WintunGetAdapterLUID")?,
                get_running_driver_version: function(module, c"WintunGetRunningDriverVersion")?,
                delete_driver: function(module, c"WintunDeleteDriver")?,
                start_session: function(module, c"WintunStartSession")?,
                end_session: function(module, c"WintunEndSession")?,
                get_read_wait_event: function(module, c"WintunGetReadWaitEvent")?,
                receive_packet: function(module, c"WintunReceivePacket")?,
                release_receive_packet: function(module, c"WintunReleaseReceivePacket")?,
                allocate_send_packet: function(module, c"WintunAllocateSendPacket")?,
                send_packet: function(module, c"WintunSendPacket")?,
            })
        }
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: nothing uses its functions any more.
        unsafe { FreeLibrary(self.module) };
    }
}

/// Finds a function in a library. `F` has to be its type.
unsafe fn function<F: Copy>(module: HMODULE, name: &CStr) -> io::Result<F> {
    // SAFETY: the module is loaded, the name ends with a 0, and the caller knows the type of the function.
    unsafe {
        let function = GetProcAddress(module, name.as_ptr().cast()).ok_or_else(io::Error::last_os_error)?;
        assert_eq!(size_of::<F>(), size_of_val(&function), "this has to be the type of a function");
        Ok(mem::transmute_copy(&function))
    }
}

/// Removes the driver from Windows. It fails if an adapter stays in use.
pub fn remove_driver(library: &Path) -> io::Result<()> {
    let library = Library::load(library)?;
    let end = Instant::now() + LONGEST_WAIT_FOR_ADAPTERS;
    loop {
        // SAFETY: it takes nothing.
        if unsafe { (library.delete_driver)() } != 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_INF_IN_USE_BY_DEVICES as i32) || Instant::now() > end {
            return Err(error);
        }
        thread::sleep(Duration::from_millis(200));
    }
}

pub struct Adapter {
    library: Library,
    adapter: Handle,
    session: Handle,
    stop: HANDLE,
    refused: AtomicU64,
}

// SAFETY: Wintun allows several threads to get and send packets at the same time.
unsafe impl Send for Adapter {}
unsafe impl Sync for Adapter {}

impl Adapter {
    /// Installs the driver if this is the first time. The number is always the same for the same adapter, so that Windows
    /// recognizes its network. The room is for packets that wait: a power of two, and 64 MB at most.
    pub fn create(library: &Path, name: &str, number: u128, room: u32) -> io::Result<Self> {
        let library = Library::load(library)?;
        let (name, kind, guid) = (wide(name), wide("Doorman"), GUID::from_u128(number));
        let create = || {
            // SAFETY: the texts end with a 0, and all of it lives longer than the call.
            let adapter = unsafe { (library.create_adapter)(name.as_ptr(), kind.as_ptr(), &guid) };
            if adapter.is_null() { Err(io::Error::last_os_error()) } else { Ok(adapter) }
        };
        let adapter = create().or_else(|error| match error.raw_os_error().map(i32::cast_unsigned) {
            // Somebody has switched it off before, and Windows has remembered that until now.
            Some(ERROR_DEVICE_NOT_AVAILABLE) => create(),
            _ => Err(error),
        })?;
        // SAFETY: the adapter is open.
        let session = unsafe { (library.start_session)(adapter, room) };
        // SAFETY: an event without a name.
        let stop = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        if session.is_null() || stop.is_null() {
            let error = io::Error::last_os_error();
            // SAFETY: nothing else uses the adapter.
            unsafe { (library.close_adapter)(adapter) };
            return Err(error);
        }
        Ok(Self { library, adapter, session, stop, refused: AtomicU64::new(0) })
    }

    /// The number by which Windows' network functions know the adapter.
    pub fn luid(&self) -> u64 {
        let mut luid = 0;
        // SAFETY: the adapter is open.
        unsafe { (self.library.get_adapter_luid)(self.adapter, &mut luid) };
        luid
    }

    pub fn driver_version(&self) -> String {
        // SAFETY: it only reads.
        let version = unsafe { (self.library.get_running_driver_version)() };
        format!("{}.{}", version >> 16, version & 0xffff)
    }

    /// Waits for the next packet. None after `stop`.
    pub fn receive(&self) -> io::Result<Option<Received<'_>>> {
        loop {
            if let Some(packet) = self.try_receive()? {
                return Ok(Some(packet));
            }
            if !self.wait(None)? {
                return Ok(None);
            }
        }
    }

    /// None if no packet is there.
    pub fn try_receive(&self) -> io::Result<Option<Received<'_>>> {
        let mut length = 0;
        // SAFETY: the session is open.
        let packet = unsafe { (self.library.receive_packet)(self.session, &mut length) };
        if packet.is_null() {
            let error = io::Error::last_os_error();
            return match error.raw_os_error().map(i32::cast_unsigned) {
                Some(ERROR_NO_MORE_ITEMS) => Ok(None),
                Some(ERROR_HANDLE_EOF) => Err(io::Error::other("somebody has switched off Doorman's network adapter")),
                _ => Err(error),
            };
        }
        // SAFETY: the memory belongs to this program until it releases the packet.
        let bytes = unsafe { slice::from_raw_parts_mut(packet, length as usize) };
        Ok(Some(Received { adapter: self, bytes }))
    }

    /// Waits until there are packets, or until the timer rings. Returns false after `stop`.
    pub fn wait(&self, timer: Option<HANDLE>) -> io::Result<bool> {
        // SAFETY: the session is open.
        let packets = unsafe { (self.library.get_read_wait_event)(self.session) };
        let handles = [self.stop, packets, timer.unwrap_or(ptr::null_mut())];
        let count = if timer.is_some() { 3 } else { 2 };
        // SAFETY: the handles are open.
        match unsafe { WaitForMultipleObjects(count, handles.as_ptr(), 0, INFINITE) } {
            WAIT_OBJECT_0 => Ok(false),
            result if result < WAIT_OBJECT_0 + count || result == WAIT_TIMEOUT => Ok(true),
            _ => Err(io::Error::last_os_error()),
        }
    }

    /// On a PC with too much to do, the adapter can be full for a moment. To wait is better than to lose a packet.
    fn room_for(&self, length: usize) -> Option<*mut u8> {
        // SAFETY: the session is open.
        let room = || unsafe { (self.library.allocate_send_packet)(self.session, length as u32) };
        let mut packet = room();
        if packet.is_null() {
            let end = Instant::now() + LONGEST_WAIT_FOR_ROOM;
            while packet.is_null() && Instant::now() < end {
                thread::yield_now();
                packet = room();
            }
        }
        (!packet.is_null()).then_some(packet)
    }

    /// Puts a packet into the adapter, as if it had come from its network. Returns false if there is no room for it.
    pub fn send(&self, length: usize, fill: impl FnOnce(&mut [u8])) -> bool {
        let Some(packet) = self.room_for(length) else {
            self.refused.fetch_add(1, Ordering::Relaxed);
            return false;
        };
        // SAFETY: Wintun has just handed over so much memory, which has held packets or zeros before. After `send_packet`,
        // nothing here uses it.
        unsafe {
            fill(slice::from_raw_parts_mut(packet, length));
            (self.library.send_packet)(self.session, packet);
        }
        true
    }

    /// How many packets the adapter had no room for. They are lost.
    pub fn refused(&self) -> u64 {
        self.refused.load(Ordering::Relaxed)
    }

    /// Ends the waiting of all threads.
    pub fn stop(&self) {
        // SAFETY: the event is open.
        unsafe { SetEvent(self.stop) };
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        // SAFETY: nobody uses the adapter any more, because this is its only owner.
        unsafe {
            (self.library.end_session)(self.session);
            (self.library.close_adapter)(self.adapter);
            CloseHandle(self.stop);
        }
    }
}

/// A packet that an app sends. It can be changed in its place.
pub struct Received<'a> {
    adapter: &'a Adapter,
    bytes: &'a mut [u8],
}

impl Deref for Received<'_> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.bytes
    }
}

impl DerefMut for Received<'_> {
    fn deref_mut(&mut self) -> &mut [u8] {
        self.bytes
    }
}

impl Drop for Received<'_> {
    fn drop(&mut self) {
        // SAFETY: the bytes are the ones that Wintun has handed over, and nothing uses them after this.
        unsafe { (self.adapter.library.release_receive_packet)(self.adapter.session, self.bytes.as_ptr()) };
    }
}
