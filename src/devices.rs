// The sound devices, and which of them apps use by default.
use windows::{
    Win32::{
        Foundation::PROPERTYKEY,
        Media::Audio::*,
        System::Com::{StructuredStorage::PROPVARIANT, *},
    },
    core::{GUID, HRESULT, IUnknown, Interface, PCWSTR, PWSTR},
};

#[derive(Clone, Default, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub current: bool,
}

const NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};
// Windows has no public call that changes the default device. This is the
// interface its own sound settings use, unchanged since Windows 7.
const POLICY: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const POLICY_INTERFACE: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
// SetDefaultEndpoint's place in that interface's table of methods.
const SET_DEFAULT: usize = 13;

unsafe fn text(value: PWSTR) -> String {
    let out = value.to_string().unwrap_or_default();
    CoTaskMemFree(Some(value.0.cast()));
    out
}

unsafe fn id_of(device: &IMMDevice) -> Option<String> {
    device.GetId().ok().map(|id| text(id))
}

unsafe fn name_of(device: &IMMDevice) -> Option<String> {
    let store = device.OpenPropertyStore(STGM_READ).ok()?;
    let value: PROPVARIANT = store.GetValue(&NAME).ok()?;
    Some(value.to_string()).filter(|n| !n.is_empty())
}

// The devices that are plugged in and switched on, by name.
pub unsafe fn list(devices: &IMMDeviceEnumerator, input: bool) -> Vec<Device> {
    let flow = if input { eCapture } else { eRender };
    let current = devices
        .GetDefaultAudioEndpoint(flow, eMultimedia)
        .ok()
        .and_then(|d| id_of(&d));
    let Ok(found) = devices.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) else {
        return Vec::new();
    };
    let mut out: Vec<Device> = (0..found.GetCount().unwrap_or_default())
        .filter_map(|i| {
            let device = found.Item(i).ok()?;
            let id = id_of(&device)?;
            Some(Device {
                name: name_of(&device).unwrap_or_else(|| "Unnamed device".into()),
                current: current.as_ref() == Some(&id),
                id,
            })
        })
        .collect();
    out.sort_by_cached_key(|d| d.name.to_lowercase());
    out
}

unsafe fn set_role(id: &str, role: ERole) -> windows::core::Result<()> {
    let object: IUnknown = CoCreateInstance(&POLICY, None, CLSCTX_ALL)?;
    let mut policy = std::ptr::null_mut();
    object.query(&POLICY_INTERFACE, &mut policy).ok()?;
    let table = *(policy as *const *const *const std::ffi::c_void);
    let set: unsafe extern "system" fn(*mut std::ffi::c_void, PCWSTR, ERole) -> HRESULT =
        std::mem::transmute(*table.add(SET_DEFAULT));
    let wide: Vec<u16> = id.encode_utf16().chain([0]).collect();
    let result = set(policy, PCWSTR(wide.as_ptr()), role);
    // Hand back the reference the query took.
    drop(IUnknown::from_raw(policy));
    result.ok()
}

// Makes a device the one every app uses, for sound and for calls alike. Apps
// told to use a particular device keep it.
pub unsafe fn choose(id: &str) {
    for role in [eConsole, eMultimedia, eCommunications] {
        let _ = set_role(id, role);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Gives each role the device it already has, so nothing changes. Prints
    // counts and results only.
    #[test]
    #[ignore = "talks to the real sound devices"]
    fn sets_the_current_devices_again() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            for input in [false, true] {
                let found = list(&devices, input);
                println!(
                    "input {input}: {} devices, {} current, {} named",
                    found.len(),
                    found.iter().filter(|d| d.current).count(),
                    found.iter().filter(|d| d.name != "Unnamed device").count()
                );
                let flow = if input { eCapture } else { eRender };
                for role in [eConsole, eMultimedia, eCommunications] {
                    let Ok(device) = devices.GetDefaultAudioEndpoint(flow, role) else {
                        continue;
                    };
                    let id = id_of(&device).unwrap();
                    let done = set_role(&id, role);
                    let kept = devices
                        .GetDefaultAudioEndpoint(flow, role)
                        .ok()
                        .and_then(|d| id_of(&d));
                    println!(
                        "role {}: {:?}, unchanged {}",
                        role.0,
                        done.map_err(|e| e.code()),
                        kept == Some(id)
                    );
                }
            }
        }
    }
}
