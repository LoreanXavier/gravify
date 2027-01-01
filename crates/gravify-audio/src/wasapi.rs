//! The devices of Windows. Not part of a build with the feature `silent`.

use crate::device::{play, Call, Choice, Device, Found, Selector, Shared, Stream, System, Want};
use crate::output::Output;
use crate::ring::Feed;
use std::sync::Arc;
use std::time::Duration;
use windows::core::{implement, w, Result, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, E_FAIL, HANDLE, PROPERTYKEY, WAIT_EVENT, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE};
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW, SetEvent, WaitForMultipleObjects,
    WaitForSingleObject, INFINITE,
};

/// How much a shared device holds, in units of 100 ns. It asks for more every 10 ms.
const BUFFER: i64 = 400_000;
/// A device that says nothing for so long is gone.
const DEAF_MS: u32 = 2000;

/// Something that threads can wait for.
struct Signal(HANDLE);

// A handle of an event may be used from any thread.
unsafe impl Send for Signal {}
unsafe impl Sync for Signal {}

impl Signal {
    fn new() -> Result<Self> {
        Ok(Self(unsafe { CreateEventW(None, false, false, None) }?))
    }

    fn set(&self) {
        let _ = unsafe { SetEvent(self.0) };
    }
}

impl Drop for Signal {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// How samples have to look for a device that is used alone.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Float,
    Int32,
    /// The upper 24 of 32 bits.
    Int24In32,
    Int24,
    Int16,
}

impl Shape {
    const ALONE: [Shape; 5] = [Shape::Int32, Shape::Int24In32, Shape::Int24, Shape::Float, Shape::Int16];

    fn format(self, rate: u32) -> WAVEFORMATEXTENSIBLE {
        let (bytes, valid) = match self {
            Self::Float | Self::Int32 => (4, 32),
            Self::Int24In32 => (4, 24),
            Self::Int24 => (3, 24),
            Self::Int16 => (2, 16),
        };
        let kind = if self == Self::Float { KSDATAFORMAT_SUBTYPE_IEEE_FLOAT } else { KSDATAFORMAT_SUBTYPE_PCM };
        WAVEFORMATEXTENSIBLE {
            Format: WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
                nChannels: 2,
                nSamplesPerSec: rate,
                nAvgBytesPerSec: rate * 2 * bytes,
                nBlockAlign: 2 * bytes as u16,
                wBitsPerSample: 8 * bytes as u16,
                cbSize: 22,
            },
            Samples: WAVEFORMATEXTENSIBLE_0 { wValidBitsPerSample: valid },
            dwChannelMask: 3,
            SubFormat: kind,
        }
    }

    fn write(self, frames: &[f32], out: &mut Vec<u8>) {
        out.clear();
        let whole = |s: &f32, top: f64| (f64::from(*s) * top).round().clamp(-top, top - 1.0) as i32;
        match self {
            Self::Float => out.extend(frames.iter().flat_map(|s| s.to_le_bytes())),
            Self::Int32 => out.extend(frames.iter().flat_map(|s| whole(s, 2147483648.0).to_le_bytes())),
            Self::Int24In32 => out.extend(frames.iter().flat_map(|s| (whole(s, 8388608.0) << 8).to_le_bytes())),
            Self::Int24 => out.extend(frames.iter().flat_map(|s| {
                let [a, b, c, _] = whole(s, 8388608.0).to_le_bytes();
                [a, b, c]
            })),
            Self::Int16 => out.extend(frames.iter().flat_map(|s| (whole(s, 32768.0) as i16).to_le_bytes())),
        }
    }
}

#[implement(IMMNotificationClient)]
struct Listener {
    shared: Arc<Shared>,
    signal: Arc<Signal>,
}

impl Listener {
    fn tell(&self) -> Result<()> {
        self.shared.change();
        self.signal.set();
        Ok(())
    }
}

impl IMMNotificationClient_Impl for Listener_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        self.tell()
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        self.tell()
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        self.tell()
    }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eConsole {
            self.tell()
        } else {
            Ok(())
        }
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

struct Windows {
    devices: IMMDeviceEnumerator,
    listener: Option<IMMNotificationClient>,
    called: Arc<Signal>,
}

impl Windows {
    fn new(shared: Arc<Shared>, called: Arc<Signal>) -> Result<Self> {
        let devices: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }?;
        let listener: IMMNotificationClient = Listener { shared, signal: called.clone() }.into();
        let heard = unsafe { devices.RegisterEndpointNotificationCallback(&listener) };
        Ok(Self { devices, listener: heard.is_ok().then_some(listener), called })
    }

    fn find(&self) -> Result<Vec<Found>> {
        let all = unsafe {
            self.devices.EnumAudioEndpoints(eRender, DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0))
        }?;
        let one = |i| -> Result<Found> {
            unsafe {
                let device = all.Item(i)?;
                let name = device.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?.to_string();
                Ok(Found { id: id(&device)?, name, available: device.GetState()? == DEVICE_STATE_ACTIVE, usual: false })
            }
        };
        let mut found: Vec<Found> = (0..unsafe { all.GetCount() }?).filter_map(|i| one(i).ok()).collect();
        found.sort_by(|a, b| b.available.cmp(&a.available).then_with(|| a.name.cmp(&b.name)));
        Ok(found)
    }

    fn device(&self, id: &str) -> Result<IMMDevice> {
        let wide: Vec<u16> = id.encode_utf16().chain([0]).collect();
        unsafe { self.devices.GetDevice(PCWSTR(wide.as_ptr())) }
    }

    fn shared(&self, device: &IMMDevice) -> Result<Open> {
        let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }?;
        let rate = crate::Silent::RATE;
        let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        let format = Shape::Float.format(rate);
        unsafe { client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER, 0, &format.Format, None) }?;
        Open::new(client, Shape::Float, rate, false, self.called.clone())
    }

    /// Tries the rate of the songs first, so that nothing has to be changed.
    fn alone(&self, device: &IMMDevice) -> Result<Open> {
        let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
        for rate in [44100, 48000, 88200, 96000] {
            for shape in Shape::ALONE {
                let format = shape.format(rate);
                let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }?;
                if unsafe { client.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, &format.Format, None) }.is_err() {
                    continue;
                }
                let mut period = 0;
                unsafe { client.GetDevicePeriod(Some(&mut period), None) }?;
                let start = |client: &IAudioClient, period| unsafe {
                    client.Initialize(AUDCLNT_SHAREMODE_EXCLUSIVE, flags, period, period, &format.Format, None)
                };
                match start(&client, period) {
                    Ok(()) => return Open::new(client, shape, rate, true, self.called.clone()),
                    Err(e) if e.code() == AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED => {
                        // The device names a size that suits it, and wants to be asked again.
                        let frames = i64::from(unsafe { client.GetBufferSize() }?);
                        let period = (10_000_000 * frames + i64::from(rate) / 2) / i64::from(rate);
                        drop(client);
                        let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }?;
                        start(&client, period)?;
                        return Open::new(client, shape, rate, true, self.called.clone());
                    }
                    Err(e) => return Err(e),
                }
            }
        }
        Err(E_FAIL.into())
    }
}

impl Drop for Windows {
    fn drop(&mut self) {
        if let Some(listener) = &self.listener {
            let _ = unsafe { self.devices.UnregisterEndpointNotificationCallback(listener) };
        }
    }
}

fn id(device: &IMMDevice) -> Result<String> {
    unsafe {
        let text = device.GetId()?;
        let id = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0 as *const _));
        Ok(id)
    }
}

impl System for Windows {
    type Stream = Open;

    fn list(&mut self) -> Vec<Found> {
        self.find().unwrap_or_default()
    }

    fn usual(&mut self) -> Option<String> {
        id(&unsafe { self.devices.GetDefaultAudioEndpoint(eRender, eConsole) }.ok()?).ok()
    }

    fn open(&mut self, id: &str, exclusive: bool) -> Option<Open> {
        let device = self.device(id).ok()?;
        // Windows can forbid it, or another program was first.
        exclusive.then(|| self.alone(&device).ok()).flatten().or_else(|| {
            let said = |e: &windows::core::Error| gravify_log::note!("output", "Windows refuses: {:#010x}", e.code().0);
            self.shared(&device).inspect_err(said).ok()
        })
    }

    fn sleep(&mut self, longest: Option<Duration>) {
        let ms = longest.map_or(INFINITE, |t| t.as_millis() as u32);
        unsafe { WaitForSingleObject(self.called.0, ms) };
    }
}

struct Open {
    client: IAudioClient,
    render: IAudioRenderClient,
    shape: Shape,
    rate: u32,
    size: u32,
    alone: bool,
    bytes: Vec<u8>,
    ready: Signal,
    called: Arc<Signal>,
}

impl Open {
    fn new(client: IAudioClient, shape: Shape, rate: u32, alone: bool, called: Arc<Signal>) -> Result<Self> {
        let ready = Signal::new()?;
        let (render, size) = unsafe {
            client.SetEventHandle(ready.0)?;
            (client.GetService()?, client.GetBufferSize()?)
        };
        Ok(Self { client, render, shape, rate, size, alone, bytes: Vec::new(), ready, called })
    }
}

impl Stream for Open {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn size(&self) -> usize {
        // A device that is used alone has two such buffers.
        self.size as usize * if self.alone { 2 } else { 1 }
    }

    fn room(&mut self) -> Option<usize> {
        if self.alone {
            return Some(self.size as usize);
        }
        let waiting = unsafe { self.client.GetCurrentPadding() }.ok()?;
        Some(self.size.saturating_sub(waiting) as usize)
    }

    fn give(&mut self, frames: &[f32]) -> bool {
        let n = (frames.len() / 2) as u32;
        if n == 0 {
            return true;
        }
        self.shape.write(frames, &mut self.bytes);
        unsafe {
            let Ok(to) = self.render.GetBuffer(n) else { return false };
            // As many bytes as the format takes for the frames that were asked for.
            std::ptr::copy_nonoverlapping(self.bytes.as_ptr(), to, self.bytes.len());
            self.render.ReleaseBuffer(n, 0).is_ok()
        }
    }

    fn start(&mut self) -> bool {
        unsafe { self.client.Start() }.is_ok()
    }

    fn stop(&mut self) {
        let _ = unsafe { self.client.Stop() };
        let _ = unsafe { self.client.Reset() };
    }

    fn wait(&mut self) -> Want {
        const CALLED: WAIT_EVENT = WAIT_EVENT(WAIT_OBJECT_0.0 + 1);
        match unsafe { WaitForMultipleObjects(&[self.ready.0, self.called.0], false, DEAF_MS) } {
            WAIT_OBJECT_0 => Want::Sound,
            CALLED => Want::Called,
            _ => Want::Gone,
        }
    }
}

/// Plays on a device of this PC. It is opened when there is something to hear for the first time.
///
/// `tell` gets the list of devices at the start and whenever it changes, on the thread of the output.
pub fn start(feed: Feed, choice: Choice, tell: impl Fn(Vec<Found>) + Send + 'static) -> (Box<dyn Output>, Selector) {
    let shared = Arc::new(Shared::new(choice));
    // This only fails when Windows has run out of everything. Then nothing plays.
    let Ok(called) = Signal::new().map(Arc::new) else {
        let selector = Selector { shared, call: Arc::new(|| {}) };
        return (Box::new(Device { selector: selector.clone(), thread: None }), selector);
    };
    let signal = called.clone();
    let call: Call = Arc::new(move || signal.set());
    let selector = Selector { shared: shared.clone(), call };
    let thread = std::thread::Builder::new().name("output".into()).spawn(move || unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let mut index = 0;
        let task = AvSetMmThreadCharacteristicsW(w!("Audio"), &mut index);
        if let Ok(system) = Windows::new(shared.clone(), called) {
            play(feed, crate::Silent::RATE, system, &shared, tell);
        }
        if let Ok(task) = task {
            let _ = AvRevertMmThreadCharacteristics(task);
        }
        if com {
            CoUninitialize();
        }
    });
    (Box::new(Device { selector: selector.clone(), thread: thread.ok() }), selector)
}
