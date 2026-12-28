use std::ffi::{CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null;

use core_foundation::base::{CFType, TCFType};
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use io_kit_sys::types::io_object_t;
use io_kit_sys::*;

use super::UsbSocket;

struct IoObject(io_object_t);

impl IoObject {
    fn owned(object: io_object_t) -> Option<Self> {
        if object == 0 {
            return None;
        }
        Some(Self(object))
    }

    fn property(&self, name: &str) -> Option<CFType> {
        let key = CFString::new(name);
        // SAFETY: the object and key are live. A non-null result is a retained CF object.
        unsafe {
            let value =
                IORegistryEntryCreateCFProperty(self.0, key.as_concrete_TypeRef(), null(), 0);
            (!value.is_null()).then(|| CFType::wrap_under_create_rule(value))
        }
    }

    fn parent(&self) -> Option<Self> {
        let mut parent = 0;
        // SAFETY: the object is live and the output points to writable storage.
        let result =
            unsafe { IORegistryEntryGetParentEntry(self.0, c"IOService".as_ptr(), &mut parent) };
        (result == 0).then(|| Self::owned(parent))?
    }
}

impl Drop for IoObject {
    fn drop(&mut self) {
        // SAFETY: this wrapper owns the IOKit reference.
        unsafe { IOObjectRelease(self.0) };
    }
}

pub(in crate::firmware) fn port(port: &str) -> Option<UsbSocket> {
    // SAFETY: IOServiceMatching takes a NUL-terminated class name. The iterator call consumes
    // the returned matching dictionary and gives us an owned iterator on success.
    let iterator = unsafe {
        let matching = IOServiceMatching(c"IOSerialBSDClient".as_ptr());
        if matching.is_null() {
            return None;
        }
        let mut iterator = 0;
        if IOServiceGetMatchingServices(0, matching, &mut iterator) != 0 {
            return None;
        }
        IoObject::owned(iterator)?
    };
    // SAFETY: the iterator is live. Each nonzero entry is a new owned reference.
    while let Some(entry) = IoObject::owned(unsafe { IOIteratorNext(iterator.0) }) {
        if ["IOCalloutDevice", "IODialinDevice"].iter().any(|key| {
            entry
                .property(key)
                .and_then(CFType::downcast_into::<CFString>)
                .is_some_and(|name| name == port)
        }) {
            return usb_ancestor(entry);
        }
    }
    None
}

pub(in crate::firmware) fn drive(path: &Path) -> Option<UsbSocket> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the path is NUL-terminated and statfs initializes the output on success.
    let info = unsafe {
        if libc::statfs(path.as_ptr(), info.as_mut_ptr()) != 0 {
            return None;
        }
        info.assume_init()
    };
    // SAFETY: statfs returns a NUL-terminated mount source.
    let source = unsafe { CStr::from_ptr(info.f_mntfromname.as_ptr()) };
    let name = CString::new(source.to_bytes().strip_prefix(b"/dev/")?).ok()?;
    // SAFETY: the BSD name is NUL-terminated. The matching call consumes the dictionary
    // and returns an owned registry reference on success.
    let disk = unsafe {
        let matching = IOBSDNameMatching(0, 0, name.as_ptr());
        if matching.is_null() {
            return None;
        }
        IoObject::owned(IOServiceGetMatchingService(0, matching))?
    };
    usb_ancestor(disk)
}

fn usb_ancestor(mut entry: IoObject) -> Option<UsbSocket> {
    loop {
        // SAFETY: entry is live and IOKit reads the NUL-terminated class strings.
        let usb_device = unsafe {
            IOObjectConformsTo(entry.0, c"IOUSBHostDevice".as_ptr().cast_mut()) != 0
                || IOObjectConformsTo(entry.0, c"IOUSBDevice".as_ptr().cast_mut()) != 0
        };
        if usb_device {
            let location = entry
                .property("locationID")?
                .downcast_into::<CFNumber>()?
                .to_i64()?;
            return (location != 0).then(|| UsbSocket(location.to_string()));
        }
        entry = entry.parent()?;
    }
}
