//! The icons of apps and sites, as pictures for a page.

use std::ffi::c_void;
use std::ptr;
use std::sync::LazyLock;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use doorman::{ACTIVITY_SOCKET, LETTER, Wanted, image_type};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{DeleteObject, HPALETTE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, IWICImagingFactory, WICBitmapEncoderNoCache,
    WICBitmapUsePremultipliedAlpha,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, STATFLAG_NONAME, STREAM_SEEK_SET,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHCreateMemStream, SIIGBF_ICONONLY,
};
use windows::core::{Error, HSTRING, Result};

pub struct Icon {
    /// The number of the request that waits for it.
    pub request: u64,
    pub content_type: &'static str,
    pub bytes: Vec<u8>,
}

type Answer = Box<dyn FnOnce(&'static str, Vec<u8>) + Send>;

/// Those of apps come from a thread that never ends, one after the other.
static APPS: LazyLock<Sender<(String, Answer)>> = LazyLock::new(|| {
    let (sender, requests) = mpsc::channel();
    thread::spawn(|| draw(requests));
    sender
});

/// Calls the function from another thread.
pub fn find_icon(of: Wanted, answer: impl FnOnce(&'static str, Vec<u8>) + Send + 'static) {
    match of {
        Wanted::IconOfApp(app) => drop(APPS.send((app, Box::new(answer)))),
        // The site may take a while, so every icon has a thread of its own.
        Wanted::IconOfSite(site) => drop(thread::spawn(move || match site.icon(ACTIVITY_SOCKET) {
            Some(icon) => answer(image_type(&icon).unwrap_or_default(), icon),
            None => answer(LETTER, site.letter().into_bytes()),
        })),
        _ => answer("text/plain", Vec::new()),
    }
}

fn draw(requests: Receiver<(String, Answer)>) {
    // SAFETY: this thread is the only one that uses what it gets from this.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    for (app, answer) in requests {
        answer("image/png", png(&app).unwrap_or_default());
    }
}

/// The icon that Explorer shows for a file.
fn png(file: &str) -> Result<Vec<u8>> {
    const PIXELS: i32 = 64; // twice the size on the page, for sharp screens
    // SAFETY: the bitmap goes back once, and the bytes get the size that the stream says.
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(file), None)?;
        let bitmap = item.GetImage(SIZE { cx: PIXELS, cy: PIXELS }, SIIGBF_ICONONLY)?;
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let picture = factory.CreateBitmapFromHBITMAP(bitmap, HPALETTE::default(), WICBitmapUsePremultipliedAlpha);
        let _ = DeleteObject(bitmap.into());
        let stream = SHCreateMemStream(None).ok_or_else(Error::from_thread)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, ptr::null_mut())?;
        let frame = frame.ok_or_else(Error::from_thread)?;
        frame.Initialize(None)?;
        frame.WriteSource(&picture?, ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut about = Default::default();
        stream.Stat(&mut about, STATFLAG_NONAME)?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut bytes = vec![0u8; about.cbSize as usize];
        stream.Read(bytes.as_mut_ptr().cast::<c_void>(), bytes.len() as u32, None).ok()?;
        Ok(bytes)
    }
}
