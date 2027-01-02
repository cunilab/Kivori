//! RP2040 CDC transport. The USB interrupt clears OUT by reading pending packets, as on Capstan.

use core::cell::RefCell;
use critical_section::Mutex;
use heapless::Deque;
use rp2040_hal::pac::{self, interrupt};
use rp2040_hal::usb::UsbBus;
use solmarin_bobber::link::requests_bootloader;
use static_cell::StaticCell;
use usb_device::class_prelude::UsbBusAllocator;
use usb_device::device::{StringDescriptors, UsbDevice, UsbDeviceBuilder, UsbVidPid};
use usbd_serial::SerialPort;

const PACKET: usize = 64;
static ALLOCATOR: StaticCell<UsbBusAllocator<UsbBus>> = StaticCell::new();
static SERIAL: StaticCell<heapless::String<32>> = StaticCell::new();
type Usb = (UsbDevice<'static, UsbBus>, SerialPort<'static, UsbBus>);
static USB: Mutex<RefCell<Option<Usb>>> = Mutex::new(RefCell::new(None));
static RX: Mutex<RefCell<Deque<u8, 1024>>> = Mutex::new(RefCell::new(Deque::new()));

pub fn init(bus: UsbBus, device_id: &[u8; 16]) {
    use core::fmt::Write as _;
    let allocator = ALLOCATOR.init(UsbBusAllocator::new(bus));
    let serial = SERIAL.init(heapless::String::new());
    for byte in device_id {
        let _ = write!(serial, "{byte:02X}");
    }
    let class = SerialPort::new(allocator);
    let device = UsbDeviceBuilder::new(allocator, UsbVidPid(0x2E8A, 0x000A))
        .strings(&[StringDescriptors::default()
            .manufacturer("Solmarin")
            .product("Solmarin Bobber")
            .serial_number(serial.as_str())])
        .expect("USB descriptors")
        .device_class(usbd_serial::USB_CLASS_CDC)
        .build();
    critical_section::with(|cs| USB.borrow_ref_mut(cs).replace((device, class)));
    // SAFETY: the interrupt's shared state is installed.
    unsafe { pac::NVIC::unmask(pac::Interrupt::USBCTRL_IRQ) };
}

fn poll(usb: &mut Usb, rx: &mut Deque<u8, 1024>) {
    usb.0.poll(&mut [&mut usb.1]);
    let mut packet = [0; PACKET];
    // A maximum of two OUT packets per call keeps interrupt work bounded. If another is
    // pending, the controller re-enters this handler and the higher-priority touch tick can run.
    for _ in 0..2 {
        let Ok(count) = usb.1.read(&mut packet) else {
            break;
        };
        for &byte in &packet[..count] {
            let _ = rx.push_back(byte);
        }
    }
    if requests_bootloader(usb.1.line_coding().data_rate(), usb.1.dtr()) {
        rp2040_hal::rom_data::reset_to_usb_boot(0, 0);
    }
}

#[interrupt]
fn USBCTRL_IRQ() {
    critical_section::with(|cs| {
        if let Some(usb) = USB.borrow_ref_mut(cs).as_mut() {
            poll(usb, &mut RX.borrow_ref_mut(cs));
        }
    });
}

pub fn read(output: &mut [u8; PACKET]) -> usize {
    critical_section::with(|cs| {
        let mut rx = RX.borrow_ref_mut(cs);
        let count = rx.len().min(output.len());
        for byte in &mut output[..count] {
            *byte = rx.pop_front().unwrap_or_default();
        }
        count
    })
}

pub fn write(bytes: &[u8]) -> usize {
    if bytes.is_empty() {
        return 0;
    }
    critical_section::with(|cs| {
        let mut usb = USB.borrow_ref_mut(cs);
        let Some(usb) = usb.as_mut() else { return 0 };
        let count = usb.1.write(&bytes[..bytes.len().min(PACKET)]).unwrap_or(0);
        poll(usb, &mut RX.borrow_ref_mut(cs));
        count
    })
}
