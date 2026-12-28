use std::mem::{offset_of, size_of};
use std::path::Path;

use windows::core::{w, GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_PropertyW, CM_Get_Device_IDW, CM_Get_Parent, SetupDiDestroyDeviceInfoList,
    SetupDiEnumDeviceInfo, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW, SetupDiOpenDevRegKey, CR_BUFFER_SMALL, CR_SUCCESS,
    DICS_FLAG_GLOBAL, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, DIREG_DEV, GUID_DEVCLASS_PORTS,
    HDEVINFO, SETUP_DI_GET_CLASS_DEVS_FLAGS, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_LocationPaths, DEVPROPTYPE, DEVPROP_TYPE_STRING_LIST,
};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Ioctl::{
    GUID_DEVINTERFACE_DISK, IOCTL_STORAGE_GET_DEVICE_NUMBER, STORAGE_DEVICE_NUMBER,
};
use windows::Win32::System::Registry::{RegCloseKey, RegGetValueW, KEY_QUERY_VALUE, RRF_RT_REG_SZ};
use windows::Win32::System::IO::DeviceIoControl;

use super::UsbSocket;

struct Devices(HDEVINFO);

impl Devices {
    fn present(class: &GUID, flags: SETUP_DI_GET_CLASS_DEVS_FLAGS) -> Option<Self> {
        // SAFETY: the class GUID is valid and the remaining optional inputs are null.
        unsafe { SetupDiGetClassDevsW(Some(class), PCWSTR::null(), None, DIGCF_PRESENT | flags) }
            .ok()
            .map(Self)
    }

    fn entries(&self) -> impl Iterator<Item = SP_DEVINFO_DATA> + '_ {
        (0..).map_while(|index| {
            let mut entry = SP_DEVINFO_DATA {
                cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };
            // SAFETY: the device set is live and the initialized structure is writable.
            unsafe { SetupDiEnumDeviceInfo(self.0, index, &mut entry) }.ok()?;
            Some(entry)
        })
    }
}

impl Drop for Devices {
    fn drop(&mut self) {
        // SAFETY: the set belongs to this wrapper.
        let _ = unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

pub(in crate::firmware) fn port(port: &str) -> Option<UsbSocket> {
    let devices = Devices::present(&GUID_DEVCLASS_PORTS, SETUP_DI_GET_CLASS_DEVS_FLAGS(0))?;
    let mut matches = devices.entries().filter(|entry| {
        registry_port_name(&devices, entry).is_some_and(|name| name.eq_ignore_ascii_case(port))
    });
    let entry = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    usb_socket(entry.DevInst)
}

fn registry_port_name(devices: &Devices, entry: &SP_DEVINFO_DATA) -> Option<String> {
    let mut name = [0u16; 32];
    let mut size = size_of::<[u16; 32]>() as u32;
    // SAFETY: entry belongs to devices. RegGetValueW writes at most the supplied buffer size.
    let result = unsafe {
        let key = SetupDiOpenDevRegKey(
            devices.0,
            entry,
            DICS_FLAG_GLOBAL.0,
            0,
            DIREG_DEV,
            KEY_QUERY_VALUE.0,
        )
        .ok()?;
        let result = RegGetValueW(
            key,
            PCWSTR::null(),
            w!("PortName"),
            RRF_RT_REG_SZ,
            None,
            Some(name.as_mut_ptr().cast()),
            Some(&mut size),
        );
        let _ = RegCloseKey(key);
        result
    };
    result.ok().ok()?;
    String::from_utf16(&name[..name.iter().position(|&ch| ch == 0)?]).ok()
}

pub(in crate::firmware) fn drive(path: &Path) -> Option<UsbSocket> {
    let letter = path.components().next()?.as_os_str().to_str()?.as_bytes();
    let &[letter, b':'] = letter else { return None };
    if !letter.is_ascii_alphabetic() {
        return None;
    }
    // The volume's parent is volmgr. Match its storage number to an actual disk interface.
    let volume: Vec<_> = format!(r"\\.\{}:", char::from(letter))
        .encode_utf16()
        .chain([0])
        .collect();
    let number = disk_number(&volume)?;
    let devices = Devices::present(&GUID_DEVINTERFACE_DISK, DIGCF_DEVICEINTERFACE)?;
    let mut sockets = devices.entries().filter_map(|entry| {
        let socket = usb_socket(entry.DevInst)?;
        let interface = disk_interface(&devices, &entry)?;
        (disk_number(&interface) == Some(number)).then_some(socket)
    });
    let socket = sockets.next()?;
    sockets.next().is_none().then_some(socket)
}

fn disk_interface(devices: &Devices, entry: &SP_DEVINFO_DATA) -> Option<Vec<u16>> {
    let mut interface = SP_DEVICE_INTERFACE_DATA {
        cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
        ..Default::default()
    };
    let mut bytes = 0;
    // SAFETY: the entry belongs to the live set and interface/bytes are valid outputs.
    unsafe {
        SetupDiEnumDeviceInterfaces(
            devices.0,
            Some(entry),
            &GUID_DEVINTERFACE_DISK,
            0,
            &mut interface,
        )
        .ok()?;
        let _ = SetupDiGetDeviceInterfaceDetailW(
            devices.0,
            &interface,
            None,
            0,
            Some(&mut bytes),
            None,
        );
    }
    if bytes < (offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath) + size_of::<u16>()) as u32
    {
        return None;
    }
    // SetupAPI uses a variable-length structure. Align storage for the fixed part and the UTF-16 tail.
    let mut buffer = vec![0u32; (bytes as usize).div_ceil(size_of::<u32>())];
    let detail = buffer
        .as_mut_ptr()
        .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
    // SAFETY: detail points to aligned storage of at least `bytes` bytes. The path occupies
    // the tail at DevicePath's offset, and the slice stays within that storage.
    unsafe {
        (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        SetupDiGetDeviceInterfaceDetailW(devices.0, &interface, Some(detail), bytes, None, None)
            .ok()?;
        let offset = offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath);
        let path = detail.cast::<u8>().add(offset).cast::<u16>();
        let tail = std::slice::from_raw_parts(path, (bytes as usize - offset) / size_of::<u16>());
        let end = tail.iter().position(|&ch| ch == 0)?;
        (end != 0).then(|| tail[..=end].to_vec())
    }
}

fn disk_number(path: &[u16]) -> Option<(u32, u32)> {
    let mut number = STORAGE_DEVICE_NUMBER::default();
    let mut returned = 0;
    // SAFETY: the path is NUL-terminated. The handle is metadata-only and closed after the
    // query. The output fits the specified buffer, and the IOCTL has no input or overlapped state.
    let result = unsafe {
        let disk = CreateFileW(
            PCWSTR(path.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            Default::default(),
            None,
        )
        .ok()?;
        let result = DeviceIoControl(
            disk,
            IOCTL_STORAGE_GET_DEVICE_NUMBER,
            None,
            0,
            Some((&raw mut number).cast()),
            size_of::<STORAGE_DEVICE_NUMBER>() as u32,
            Some(&mut returned),
            None,
        );
        let _ = CloseHandle(disk);
        result
    };
    result.ok()?;
    (returned as usize == size_of::<STORAGE_DEVICE_NUMBER>() && number.DeviceNumber != u32::MAX)
        .then_some((number.DeviceType, number.DeviceNumber))
}

fn usb_socket(mut node: u32) -> Option<UsbSocket> {
    loop {
        let mut id = [0u16; 200]; // MAX_DEVICE_ID_LEN
                                  // SAFETY: the buffer is writable. CM reads only the given node and writes within the slice.
        if unsafe { CM_Get_Device_IDW(node, &mut id, 0) } != CR_SUCCESS {
            return None;
        }
        let id = String::from_utf16(&id[..id.iter().position(|&ch| ch == 0)?]).ok()?;
        if is_usb_device(&id) {
            return location_paths(node);
        }
        let mut parent = 0;
        // SAFETY: only node's parent is queried and the output is valid writable storage.
        if unsafe { CM_Get_Parent(&mut parent, node, 0) } != CR_SUCCESS {
            return None;
        }
        node = parent;
    }
}

fn is_usb_device(id: &str) -> bool {
    let id = id.to_ascii_uppercase();
    let mut fields = id.split('\\');
    fields.next() == Some("USB")
        && fields
            .next()
            .is_some_and(|hardware| hardware.starts_with("VID_") && !hardware.contains("&MI_"))
}

fn location_paths(node: u32) -> Option<UsbSocket> {
    let mut kind = DEVPROPTYPE::default();
    let mut bytes = 0;
    // SAFETY: kind and bytes are valid outputs. A null data buffer asks for the size.
    let result = unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            &DEVPKEY_Device_LocationPaths,
            &mut kind,
            None,
            &mut bytes,
            0,
        )
    };
    if result != CR_BUFFER_SMALL || bytes % 2 != 0 {
        return None;
    }
    let mut paths = vec![0u16; bytes as usize / size_of::<u16>()];
    // SAFETY: the data buffer is writable and its byte length is supplied to CM.
    let result = unsafe {
        CM_Get_DevNode_PropertyW(
            node,
            &DEVPKEY_Device_LocationPaths,
            &mut kind,
            Some(paths.as_mut_ptr().cast()),
            &mut bytes,
            0,
        )
    };
    if result != CR_SUCCESS || kind != DEVPROP_TYPE_STRING_LIST || bytes % 2 != 0 {
        return None;
    }
    parse_location_paths(paths.get(..bytes as usize / size_of::<u16>())?)
}

fn parse_location_paths(paths: &[u16]) -> Option<UsbSocket> {
    if !paths.ends_with(&[0, 0]) {
        return None;
    }
    let mut location = None;
    for path in paths
        .split(|&ch| ch == 0)
        .take_while(|path| !path.is_empty())
    {
        let path = String::from_utf16(path).ok()?.to_ascii_uppercase();
        let port = |component: &str, prefix: &str| {
            component
                .strip_prefix(prefix)
                .and_then(|value| value.strip_suffix(')'))
                .is_some_and(|digits| {
                    !digits.is_empty() && digits.bytes().all(|ch| ch.is_ascii_digit())
                })
        };
        let mut components = path.split('#').skip_while(|part| !port(part, "USBROOT("));
        if components.next().is_none()
            || !components.next().is_some_and(|part| port(part, "USB("))
            || !components.all(|part| port(part, "USB("))
        {
            continue;
        }
        if location.as_ref().is_some_and(|previous| previous != &path) {
            return None;
        }
        location = Some(path);
    }
    location.map(UsbSocket)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_usb_device_supplies_its_socket() {
        assert!(is_usb_device(r"USB\VID_2E8A&PID_000A\123"));
        assert!(is_usb_device(r"USB\VID_2E8A&PID_0003\123"));
        assert!(!is_usb_device(r"USB\VID_2E8A&PID_0003&MI_00\123"));
        assert!(!is_usb_device(r"USBSTOR\DISK&VEN_RPI\123"));
        assert!(!is_usb_device(r"ROOT\volmgr\123"));
    }

    #[test]
    fn windows_location_paths_preserve_the_hub_and_socket() {
        let parse = |paths: &str| parse_location_paths(&paths.encode_utf16().collect::<Vec<_>>());
        let serial = parse("PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(6)\0\0");
        let boot = parse("pciroot(0)#pci(1400)#usbroot(0)#usb(6)\0\0");
        assert!(serial.is_some());
        assert_eq!(serial, boot);
        assert_ne!(serial, parse("PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(7)\0\0"));
        assert_eq!(
            parse("PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(6)#USBMI(0)\0\0"),
            None
        );
        assert_ne!(
            serial,
            parse("PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(6)#USB(6)\0\0")
        );
        assert_eq!(parse("PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(6)\0PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(7)\0\0"), None);
    }
}
