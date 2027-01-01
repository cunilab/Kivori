use std::fs;
use std::os::linux::fs::MetadataExt;
use std::path::Path;

use super::UsbSocket;

pub(in crate::firmware) fn port(port: &str) -> Option<UsbSocket> {
    let tty = Path::new(port).file_name()?;
    let device = Path::new("/sys/class/tty").join(tty).join("device");
    usb_ancestor(&device)
}

pub(in crate::firmware) fn drive(path: &Path) -> Option<UsbSocket> {
    // st_dev is the mounted filesystem's block device, including the partition if there is one.
    let device = fs::metadata(path).ok()?.st_dev();
    let block = format!(
        "/sys/dev/block/{}:{}",
        libc::major(device),
        libc::minor(device)
    );
    usb_ancestor(Path::new(&block))
}

fn usb_ancestor(path: &Path) -> Option<UsbSocket> {
    let device = fs::canonicalize(path).ok()?;
    // A USB interface also has a uevent, but only the USB device has DEVTYPE=usb_device.
    let usb = device.ancestors().find(|parent| {
        fs::read_to_string(parent.join("uevent"))
            .is_ok_and(|info| info.lines().any(|line| line == "DEVTYPE=usb_device"))
    })?;
    Some(UsbSocket(usb.to_str()?.to_owned()))
}
