//! The DMX widget, the piggy: its own thread, sending the newest frame at the frame rate.
//!
//! The widget holds no firmware of its own, so every time it appears it is taken through its
//! whole life: wait for it on the bus, upload the firmware if it is a bare bootloader, wait for
//! it to come back loaded, enter transmit mode, then send. An unplug, or any other failure, is
//! logged and the thread goes back to waiting: losing the widget costs the light, never the
//! program.
//!
//! The transport and the lifecycle follow `dmx-piggy`'s `sacn-relay` example, which runs on
//! macOS. Its USB calls block, so the crate's async calls are driven by a trivial `block_on`
//! rather than an executor.

use crate::latest::Latest;
use crate::patch::SLOTS;
use dmx_piggy::identity::{PID_LOADED, PID_UNLOADED, State, VID};
use dmx_piggy::{Transport, Universe, Widget, device};
use nusb::MaybeFuture;
use nusb::transfer::{
    Buffer, Bulk, ControlIn, ControlOut, ControlType, In, Out, Recipient, TransferError,
};
use std::convert::Infallible;
use std::error::Error;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

/// The widget's firmware, from Hog PC, embedded at build time. Not in git: see `.gitignore`.
const FIRMWARE: &[u8] = include_bytes!("../firmware/hesf0001.bin");
const _: () = assert!(
    dmx_piggy::firmware::is_intel_hex(FIRMWARE),
    "cerebellum/firmware/hesf0001.bin is not an Intel HEX image"
);

/// How often the bus is looked at while no widget is there.
const DEVICE_POLL: Duration = Duration::from_millis(500);
/// How long to wait after a failure that was not an unplug, before trying again.
const RETRY_AFTER: Duration = Duration::from_secs(5);
/// Per-transfer timeouts: control transfers, and the status reads that an idle endpoint
/// answers with nothing.
const USB_TIMEOUT: Duration = Duration::from_millis(500);
const USB_IN_TIMEOUT: Duration = Duration::from_millis(100);

type Failure = Box<dyn Error + Send + Sync>;

/// Starts the dmx-piggy thread, sending whatever `frames` holds last, `period` apart.
pub fn spawn(frames: Latest<[u8; SLOTS]>, period: Duration) {
    thread::Builder::new()
        .name("dmx-piggy".into())
        .spawn(move || run(&frames, period))
        .expect("cannot start the dmx-piggy thread");
}

fn run(frames: &Latest<[u8; SLOTS]>, period: Duration) -> ! {
    loop {
        let host = wait_for_widget();
        match stream(host, frames, period) {
            Ok(never) => match never {},
            Err(e) if !widget_present() => eprintln!("dmx-piggy: unplugged ({e}); waiting for it"),
            Err(e) => {
                eprintln!("dmx-piggy: {e}; trying again in {}s", RETRY_AFTER.as_secs());
                thread::sleep(RETRY_AFTER);
            }
        }
    }
}

/// Takes one widget from wherever it is in its life to streaming, and streams until it fails.
fn stream(
    mut host: Host,
    frames: &Latest<[u8; SLOTS]>,
    period: Duration,
) -> Result<Infallible, Failure> {
    match block_on(device::probe(&mut host)).map_err(|e| failure("probing", e))? {
        State::Unloaded => {
            eprintln!("dmx-piggy: bootloader; uploading the firmware");
            block_on(dmx_piggy::upload(&mut host, FIRMWARE)).map_err(|e| failure("uploading", e))?;
            // It drops off the bus and comes back as the loaded product.
            host = wait_for_pid(PID_LOADED)?;
        }
        State::Loaded => eprintln!("dmx-piggy: firmware already loaded"),
        other => return Err(format!("unexpected state {other:?}").into()),
    }

    let mut widget = Widget::new(host);
    // It boots idle and drives nothing until told to transmit.
    block_on(widget.start()).map_err(|e| failure("entering transmit mode", e))?;
    eprintln!("dmx-piggy: sending");

    let mut universe = Universe::new();
    let mut next = Instant::now();
    loop {
        *universe.channels_mut() = frames.get();
        block_on(widget.send(&universe)).map_err(|e| failure("sending", e))?;
        next += period;
        match next.checked_duration_since(Instant::now()) {
            Some(wait) => thread::sleep(wait),
            None => {
                eprintln!("dmx-piggy: {:?} behind; counting again from now", next.elapsed());
                next = Instant::now();
            }
        }
    }
}

fn failure<E: core::fmt::Debug>(what: &str, e: dmx_piggy::Error<E>) -> Failure {
    format!("{what}: {e:?}").into()
}

/// Waits for a widget of either identity and opens it. A failure to open is logged when it
/// changes, so a standing one says its piece once.
fn wait_for_widget() -> Host {
    let mut announced = false;
    let mut last_complaint = None;
    loop {
        for pid in [PID_UNLOADED, PID_LOADED] {
            match Host::try_open(pid) {
                Ok(Some(host)) => {
                    eprintln!("dmx-piggy: found ({VID:#06x}:{pid:#06x})");
                    return host;
                }
                Ok(None) => {}
                Err(e) => {
                    let complaint = e.to_string();
                    if last_complaint.as_ref() != Some(&complaint) {
                        eprintln!("dmx-piggy: cannot open it: {complaint}");
                        last_complaint = Some(complaint);
                    }
                }
            }
        }
        if !announced {
            eprintln!("dmx-piggy: waiting for it on the USB bus");
            announced = true;
        }
        thread::sleep(DEVICE_POLL);
    }
}

/// Waits briefly for the loaded widget as it comes back after the upload. Not back in time is
/// an error, which carries the last reason it would not open, if there was one.
fn wait_for_pid(pid: u16) -> Result<Host, Failure> {
    let mut last_failure = None;
    for _ in 0..50 {
        match Host::try_open(pid) {
            Ok(Some(host)) => return Ok(host),
            Ok(None) => {}
            Err(e) => last_failure = Some(e),
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(match last_failure {
        Some(e) => format!("not back as {VID:#06x}:{pid:#06x} after the upload: {e}").into(),
        None => format!("not back as {VID:#06x}:{pid:#06x} after the upload").into(),
    })
}

/// Whether a widget of either identity is on the bus. If the bus cannot be read, that is said,
/// and the widget is taken to be there, so the failure that asked is reported as it was.
fn widget_present() -> bool {
    match nusb::list_devices().wait() {
        Ok(mut devices) => devices
            .any(|d| d.vendor_id() == VID && matches!(d.product_id(), PID_UNLOADED | PID_LOADED)),
        Err(e) => {
            eprintln!("dmx-piggy: cannot list the USB devices: {e}");
            true
        }
    }
}

/// Runs a future whose work is done by blocking calls, so it finishes on its first poll. One
/// that pends would wait for a wake that nothing sends, so that is a bug, and panics.
fn block_on<F: Future>(future: F) -> F::Output {
    let mut cx = Context::from_waker(Waker::noop());
    match pin!(future).poll(&mut cx) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("dmx-piggy: a transfer pended, and the transport only blocks"),
    }
}

/// The widget's USB transport over `nusb`: interface 0 for control transfers, and the DMX
/// bulk OUT endpoint opened on first use, with one buffer reused for every frame.
struct Host {
    interface: nusb::Interface,
    dmx_out: Option<nusb::Endpoint<Bulk, Out>>,
    frame: Option<Buffer>,
}

impl Host {
    fn try_open(pid: u16) -> Result<Option<Self>, Failure> {
        let Some(info) = nusb::list_devices()
            .wait()?
            .find(|d| d.vendor_id() == VID && d.product_id() == pid)
        else {
            return Ok(None);
        };
        let device = info.open().wait()?;
        let interface = match device.claim_interface(0).wait() {
            Ok(interface) => interface,
            // macOS leaves a vendor-specific device no driver matched unconfigured, and an
            // unconfigured device has no interface to claim. Configure it and claim again;
            // if that does not help either, both failures are said.
            Err(claim) => configure_and_claim(&device).map_err(|configure| {
                format!("claiming interface 0: {claim}; configuring and claiming it: {configure}")
            })?,
        };
        Ok(Some(Self { interface, dmx_out: None, frame: None }))
    }
}

/// Selects the device's configuration and claims interface 0. Setting the configuration
/// fails for a moment while macOS still holds a just-closed handle, or while the device
/// settles after the upload, so it is retried briefly.
fn configure_and_claim(device: &nusb::Device) -> Result<nusb::Interface, Failure> {
    let config = device
        .configurations()
        .next()
        .map(|c| c.configuration_value())
        .ok_or("no configuration descriptors")?;
    let mut attempts = 0;
    loop {
        match device.set_configuration(config).wait() {
            Ok(()) => break,
            Err(_) if attempts < 20 => {
                attempts += 1;
                thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(device.claim_interface(0).wait()?)
}

/// `bmRequestType`'s type field, as `nusb` models it.
fn control_type(request_type: u8) -> ControlType {
    match (request_type >> 5) & 0b11 {
        0 => ControlType::Standard,
        1 => ControlType::Class,
        _ => ControlType::Vendor,
    }
}

/// `bmRequestType`'s recipient field, as `nusb` models it.
fn recipient(request_type: u8) -> Recipient {
    match request_type & 0x1f {
        0 => Recipient::Device,
        1 => Recipient::Interface,
        2 => Recipient::Endpoint,
        _ => Recipient::Other,
    }
}

impl Transport for Host {
    type Error = Failure;

    async fn control_out(
        &mut self,
        request_type: u8,
        request: u8,
        value: u16,
        index: u16,
        data: &[u8],
    ) -> Result<(), Failure> {
        let control = ControlOut {
            control_type: control_type(request_type),
            recipient: recipient(request_type),
            request,
            value,
            index,
            data,
        };
        self.interface.control_out(control, USB_TIMEOUT).wait()?;
        Ok(())
    }

    async fn control_in(
        &mut self,
        request_type: u8,
        request: u8,
        value: u16,
        index: u16,
        buf: &mut [u8],
    ) -> Result<usize, Failure> {
        let control = ControlIn {
            control_type: control_type(request_type),
            recipient: recipient(request_type),
            request,
            value,
            index,
            length: u16::try_from(buf.len())?,
        };
        let got = self.interface.control_in(control, USB_TIMEOUT).wait()?;
        let n = got.len().min(buf.len());
        buf[..n].copy_from_slice(&got[..n]);
        Ok(n)
    }

    async fn bulk_out(&mut self, endpoint: u8, data: &[u8]) -> Result<(), Failure> {
        if self.dmx_out.is_none() {
            self.dmx_out = Some(self.interface.endpoint::<Bulk, Out>(endpoint)?);
            self.frame = Some(Buffer::new(dmx_piggy::dmx::CHANNELS));
        }
        let endpoint = self.dmx_out.as_mut().expect("opened above");
        let mut buf = self.frame.take().expect("reclaimed after every transfer");
        buf.clear();
        buf.extend_from_slice(data);
        // Reclaim the buffer before surfacing an error, so a failed transfer does not lose it.
        let completion = endpoint.transfer_blocking(buf, USB_TIMEOUT);
        self.frame = Some(completion.buffer);
        completion.status?;
        Ok(())
    }

    async fn bulk_in(&mut self, endpoint: u8, buf: &mut [u8]) -> Result<usize, Failure> {
        let mut endpoint = self.interface.endpoint::<Bulk, In>(endpoint)?;
        let completion = endpoint.transfer_blocking(Buffer::new(buf.len()), USB_IN_TIMEOUT);
        match completion.status {
            Ok(()) => {
                let n = completion.buffer.len().min(buf.len());
                buf[..n].copy_from_slice(&completion.buffer[..n]);
                Ok(n)
            }
            // The timeout ran out with nothing queued, which nusb reports as a cancel: an idle
            // status endpoint, which the crate's `Transport` asks to be `Ok(0)`.
            Err(TransferError::Cancelled) => Ok(0),
            Err(e) => Err(e.into()),
        }
    }
}
