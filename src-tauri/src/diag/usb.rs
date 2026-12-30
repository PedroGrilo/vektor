//! USB devices that drop and come back while the game runs: a wheel, headset or
//! hub that disconnects for a moment looks like a game bug to the player.
//! Windows tells us about every arrival and removal, so nothing is polled.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsbEvent {
    /// Seconds since the start of the diagnosis.
    pub t: f32,
    pub name: String,
    /// True: connected. False: disconnected.
    pub connected: bool,
}

/// `\\?\USB#VID_346E&PID_0004#3A00...#{a5dcbf10-...}` -> `USB\VID_346E&PID_0004\3A00...`
fn instance_id(symbolic_link: &str) -> Option<String> {
    let s = symbolic_link.strip_prefix(r"\\?\")?;
    let (id, _) = s.rsplit_once('#')?;
    id.to_uppercase().starts_with("USB#").then(|| id.replace('#', "\\"))
}

/// "VID_346E&PID_0004", to name a device Windows has no description for. The
/// serial number that follows is left out: it identifies the user's hardware.
fn fallback_name(instance_id: &str) -> String {
    match instance_id.split('\\').nth(1) {
        Some(model) if !model.is_empty() => format!("Aparelho USB {model}"),
        _ => "Aparelho USB".into(),
    }
}

/// A device that dropped at least once.
#[derive(Debug, Clone, PartialEq)]
pub struct Drops {
    pub name: String,
    pub count: u32,
    /// It came back every time.
    pub returned: bool,
}

/// Devices that disconnected, most drops first.
pub fn drops(events: &[UsbEvent]) -> Vec<Drops> {
    let mut out: Vec<Drops> = Vec::new();
    for e in events {
        match out.iter_mut().find(|d| d.name == e.name) {
            Some(d) => {
                d.count += u32::from(!e.connected);
                d.returned = e.connected;
            }
            None if !e.connected => out.push(Drops { name: e.name.clone(), count: 1, returned: false }),
            None => {}
        }
    }
    out.sort_by_key(|d| std::cmp::Reverse(d.count));
    out
}

/// Several devices leaving within a second share something: a hub, a cable or the controller.
pub fn hub_drop(events: &[UsbEvent]) -> bool {
    let gone: Vec<&UsbEvent> = events.iter().filter(|e| !e.connected).collect();
    gone.iter().any(|a| {
        let mut names: Vec<&str> = gone.iter().filter(|b| (b.t - a.t).abs() <= 1.0).map(|b| b.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        names.len() >= 3
    })
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::sync::Mutex;

    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_DevNode_PropertyW, CM_LOCATE_DEVNODE_PHANTOM, CM_Locate_DevNodeW, CM_NOTIFY_ACTION,
        CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL, CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL, CM_NOTIFY_EVENT_DATA,
        CM_NOTIFY_FILTER, CM_NOTIFY_FILTER_0, CM_NOTIFY_FILTER_0_0, CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
        CM_Register_Notification, CM_Unregister_Notification, CR_SUCCESS, HCMNOTIFICATION,
    };
    use windows::Win32::Devices::Properties::{
        DEVPKEY_Device_BusReportedDeviceDesc, DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_FriendlyName, DEVPROP_TYPE_STRING,
        DEVPROPTYPE,
    };
    use windows::Win32::Foundation::DEVPROPKEY;
    use windows::core::{GUID, HSTRING};

    use super::{fallback_name, instance_id};
    use crate::win::etw::clock;

    /// GUID_DEVINTERFACE_USB_DEVICE
    const USB_DEVICE: GUID = GUID::from_u128(0xa5dcbf10_6530_11d2_901f_00c04fb951ed);
    const MAX_QUEUED: usize = 1000;

    /// (tick, symbolic link, connected), filled by the callback.
    static QUEUE: Mutex<Vec<(i64, String, bool)>> = Mutex::new(Vec::new());

    unsafe extern "system" fn on_change(
        _: HCMNOTIFICATION,
        _: *const c_void,
        action: CM_NOTIFY_ACTION,
        data: *const CM_NOTIFY_EVENT_DATA,
        size: u32,
    ) -> u32 {
        let connected = match action {
            CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL => true,
            CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL => false,
            _ => return 0,
        };
        // The link is a NUL-terminated string at the end of the structure, `size` bytes in all.
        let offset = std::mem::offset_of!(CM_NOTIFY_EVENT_DATA, u) + size_of::<GUID>();
        let Some(chars) = (size as usize).checked_sub(offset).map(|b| b / 2).filter(|_| !data.is_null()) else { return 0 };
        // SAFETY: Windows passes `size` valid bytes for the duration of the callback.
        let link = unsafe {
            let p = data.cast::<u8>().add(offset);
            (0..chars).map(|i| p.add(i * 2).cast::<u16>().read_unaligned()).take_while(|c| *c != 0).collect::<Vec<u16>>()
        };
        if let Ok((now, _)) = clock() {
            let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            if q.len() < MAX_QUEUED {
                q.push((now, String::from_utf16_lossy(&link), connected));
            }
        }
        0
    }

    pub struct Watcher(HCMNOTIFICATION);

    // SAFETY: the registration handle can be released from any thread.
    unsafe impl Send for Watcher {}

    impl Watcher {
        pub fn start() -> Option<Watcher> {
            QUEUE.lock().unwrap_or_else(|e| e.into_inner()).clear();
            let filter = CM_NOTIFY_FILTER {
                cbSize: size_of::<CM_NOTIFY_FILTER>() as u32,
                FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
                u: CM_NOTIFY_FILTER_0 { DeviceInterface: CM_NOTIFY_FILTER_0_0 { ClassGuid: USB_DEVICE } },
                ..Default::default()
            };
            let mut handle = HCMNOTIFICATION::default();
            // SAFETY: the filter is complete and the callback is a static function.
            let r = unsafe { CM_Register_Notification(&filter, None, Some(on_change), &mut handle) };
            (r == CR_SUCCESS).then_some(Watcher(handle))
        }

        /// Changes since the last call: (tick, device name, connected).
        pub fn take(&self) -> Vec<(i64, String, bool)> {
            let raw = std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|e| e.into_inner()));
            raw.into_iter().filter_map(|(tick, link, on)| Some((tick, device_name(&instance_id(&link)?), on))).collect()
        }
    }

    impl Drop for Watcher {
        fn drop(&mut self) {
            // SAFETY: registered in `start`, released once. Waits for a running callback.
            unsafe {
                let _ = CM_Unregister_Notification(self.0);
            }
        }
    }

    fn property(node: u32, key: &DEVPROPKEY) -> Option<String> {
        let mut buf = [0u16; 256];
        let mut bytes = size_of_val(&buf) as u32;
        let mut kind = DEVPROPTYPE::default();
        // SAFETY: `buf` holds `bytes` bytes; the other pointers are live locals.
        let r = unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, Some(buf.as_mut_ptr().cast()), &mut bytes, 0) };
        if r != CR_SUCCESS || kind != DEVPROP_TYPE_STRING {
            return None;
        }
        let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        let text = String::from_utf16_lossy(&buf[..len]).trim().to_string();
        (!text.is_empty()).then_some(text)
    }

    /// The name the device gives itself ("MOZA R9 Base"), or else Windows' generic one.
    fn device_name(id: &str) -> String {
        let mut node = 0u32;
        // PHANTOM: the device may already be gone.
        // SAFETY: the string outlives the call; `node` is an out-pointer.
        let r = unsafe { CM_Locate_DevNodeW(&mut node, &HSTRING::from(id), CM_LOCATE_DEVNODE_PHANTOM) };
        if r != CR_SUCCESS {
            return fallback_name(id);
        }
        [DEVPKEY_Device_BusReportedDeviceDesc, DEVPKEY_Device_FriendlyName, DEVPKEY_Device_DeviceDesc]
            .iter()
            .find_map(|k| property(node, k))
            .unwrap_or_else(|| fallback_name(id))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// The callback with the variable-length structure Windows passes.
        #[test]
        fn reads_the_link_after_the_structure() {
            const LINK: &str = r"\\?\USB#VID_346E&PID_0004#3A00#{a5dcbf10-6530-11d2-901f-00c04fb951ed}";
            let offset = std::mem::offset_of!(CM_NOTIFY_EVENT_DATA, u) + size_of::<GUID>();
            let text: Vec<u16> = LINK.encode_utf16().chain(Some(0)).collect();
            let mut raw = vec![0u64; (offset + text.len() * 2).div_ceil(8)];
            let size = (offset + text.len() * 2) as u32;
            // SAFETY: `raw` holds `size` bytes: zeroed fields and then the text.
            unsafe {
                std::ptr::copy_nonoverlapping(text.as_ptr().cast::<u8>(), raw.as_mut_ptr().cast::<u8>().add(offset), text.len() * 2);
                let data = raw.as_ptr().cast();
                let none = HCMNOTIFICATION::default();
                on_change(none, std::ptr::null(), CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL, data, size);
                on_change(none, std::ptr::null(), CM_NOTIFY_ACTION(99), data, size);
                on_change(none, std::ptr::null(), CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL, std::ptr::null(), size);
            }
            let q = std::mem::take(&mut *QUEUE.lock().unwrap());
            assert_eq!(q.len(), 1);
            assert_eq!((q[0].1.as_str(), q[0].2), (LINK, false));
            // A device that is no longer there still gets a name.
            assert!(!device_name(&instance_id(LINK).unwrap()).is_empty());
        }
    }
}

#[cfg(windows)]
pub use imp::Watcher;

#[cfg(test)]
mod tests {
    use super::*;

    fn e(t: f32, name: &str, connected: bool) -> UsbEvent {
        UsbEvent { t, name: name.into(), connected }
    }

    #[test]
    fn links_become_instance_ids() {
        let link = r"\\?\USB#VID_346E&PID_0004#3A004B0013#{a5dcbf10-6530-11d2-901f-00c04fb951ed}";
        assert_eq!(instance_id(link).as_deref(), Some(r"USB\VID_346E&PID_0004\3A004B0013"));
        assert_eq!(instance_id(r"\\?\HID#x#{y}"), None);
        assert_eq!(instance_id("garbage"), None);
    }

    #[test]
    fn fallback_names_hide_the_serial_number() {
        assert_eq!(fallback_name(r"USB\VID_346E&PID_0004\3A004B0013"), "Aparelho USB VID_346E&PID_0004");
        assert_eq!(fallback_name("USB"), "Aparelho USB");
    }

    #[test]
    fn counts_drops() {
        let v = drops(&[e(1.0, "Volante", false), e(2.0, "Volante", true), e(9.0, "Volante", false), e(9.5, "Pen", true)]);
        assert_eq!(v, vec![Drops { name: "Volante".into(), count: 2, returned: false }]);
        assert!(drops(&[e(1.0, "Pen", true)]).is_empty());
    }

    #[test]
    fn devices_leaving_together_point_at_the_hub() {
        let together = [e(5.0, "Pedais", false), e(5.1, "Manete", false), e(5.2, "Hub", false)];
        assert!(hub_drop(&together));
        let apart = [e(5.0, "Pedais", false), e(60.0, "Manete", false), e(90.0, "Hub", false)];
        assert!(!hub_drop(&apart));
        assert!(!hub_drop(&[]));
    }
}
