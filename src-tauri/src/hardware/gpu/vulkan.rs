use super::{library, Handle, Status};
use std::{ffi::{c_char, c_void, CStr}, ptr};

#[repr(C)]
struct InstanceCreateInfo {
    kind: u32,
    next: *const c_void,
    flags: u32,
    app: *const c_void,
    layer_count: u32,
    layers: *const *const c_char,
    extension_count: u32,
    extensions: *const *const c_char,
}

// VkPhysicalDeviceProperties has a fixed core ABI. Read only its identification
// prefix, leaving aligned space for pipelineCacheUUID, limits and sparseProperties.
#[repr(C, align(8))]
struct Properties {
    api_version: u32, driver_version: u32, vendor_id: u32, device_id: u32,
    device_type: u32, name: [u8; 256], tail: [u8; 4096],
}

pub(super) fn probe() -> (Option<bool>, Option<String>) {
    let lib = match library("vulkan-1.dll") { Ok(lib) => lib, Err(status) => return (status, None) };
    unsafe {
        let symbols = (
            lib.get::<unsafe extern "system" fn(*const InstanceCreateInfo, *const c_void, *mut Handle) -> Status>(b"vkCreateInstance\0"),
            lib.get::<unsafe extern "system" fn(Handle, *const c_void)>(b"vkDestroyInstance\0"),
            lib.get::<unsafe extern "system" fn(Handle, *mut u32, *mut Handle) -> Status>(b"vkEnumeratePhysicalDevices\0"),
            lib.get::<unsafe extern "system" fn(Handle, *mut Properties)>(b"vkGetPhysicalDeviceProperties\0"),
        );
        let (Ok(create), Ok(destroy), Ok(enumerate), Ok(properties)) = symbols else { return (None, None) };
        let info = InstanceCreateInfo { kind: 1, next: ptr::null(), flags: 0, app: ptr::null(), layer_count: 0, layers: ptr::null(), extension_count: 0, extensions: ptr::null() };
        let mut instance = ptr::null_mut();
        match create(&info, ptr::null(), &mut instance) {
            -9 => return (Some(false), None), // VK_ERROR_INCOMPATIBLE_DRIVER
            0 if !instance.is_null() => {},
            _ => return (None, None),
        }
        let mut devices = [ptr::null_mut(); 64];
        let mut count = devices.len() as u32;
        let status = enumerate(instance, &mut count, devices.as_mut_ptr());
        let mut selected = None;
        if matches!(status, 0 | 5) {
            for &device in devices.iter().take(count as usize).filter(|d| !d.is_null()) {
                let mut props: Properties = std::mem::zeroed();
                properties(device, &mut props);
                // Only integrated or discrete GPUs, preferring a discrete card.
                if matches!(props.device_type, 1 | 2) {
                    selected = CStr::from_bytes_until_nul(&props.name).ok()
                        .map(|s| s.to_string_lossy().into_owned()).filter(|s| !s.is_empty()).or(selected);
                    if props.device_type == 2 && selected.is_some() { break; }
                }
            }
        }
        destroy(instance, ptr::null());
        let available = if selected.is_some() { Some(true) } else if status == 0 { Some(false) } else { None };
        (available, selected)
    }
}
