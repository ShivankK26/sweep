//! Reads properties from the I/O Registry, the tree of devices that `ioreg` prints.
//! Strictly read-only, and needs no permissions.
#![allow(unsafe_code)]

use std::{
    ffi::{CStr, c_char, c_void},
    ptr::NonNull,
};

use objc2_core_foundation::{
    CFData, CFDictionary, CFNumber, CFRetained, CFString, CFType, ConcreteType,
};

type IoObject = u32;

/// `kIOMainPortDefault`.
const MAIN_PORT: u32 = 0;

// From <IOKit/IOKitLib.h>.
#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IORegistryEntryFromPath(main_port: u32, path: *const c_char) -> IoObject;
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(main_port: u32, matching: *mut c_void) -> IoObject;
    fn IOServiceGetMatchingServices(
        main_port: u32,
        matching: *mut c_void,
        existing: *mut IoObject,
    ) -> i32;
    fn IOIteratorNext(iterator: IoObject) -> IoObject;
    fn IORegistryEntryCreateCFProperty(
        entry: IoObject,
        key: *const CFString,
        allocator: *const c_void,
        options: u32,
    ) -> *const CFType;
    fn IOObjectRelease(object: IoObject) -> i32;
}

/// One entry of the registry, released when dropped.
pub struct Entry(IoObject);

impl Drop for Entry {
    fn drop(&mut self) {
        // SAFETY: we own this reference, and give it back once.
        unsafe { IOObjectRelease(self.0) };
    }
}

impl Entry {
    fn new(object: IoObject) -> Option<Self> {
        (object != 0).then_some(Self(object))
    }

    /// Such as `IODeviceTree:/product`.
    pub fn at(path: &CStr) -> Option<Self> {
        // SAFETY: a valid C string. The result is ours to release.
        Self::new(unsafe { IORegistryEntryFromPath(MAIN_PORT, path.as_ptr()) })
    }

    /// The first service of a class, such as `AppleSmartBattery`.
    pub fn service(class: &CStr) -> Option<Self> {
        // SAFETY: a valid C string. The matching dictionary is handed over to the next
        // call, which releases it; the result is ours to release.
        unsafe {
            let matching = IOServiceMatching(class.as_ptr());
            if matching.is_null() {
                return None;
            }
            Self::new(IOServiceGetMatchingService(MAIN_PORT, matching))
        }
    }

    /// Every service of a class.
    pub fn services(class: &CStr) -> Vec<Self> {
        let mut iterator: IoObject = 0;
        // SAFETY: as in `service`, and `iterator` is valid for writes.
        let result = unsafe {
            let matching = IOServiceMatching(class.as_ptr());
            if matching.is_null() {
                return Vec::new();
            }
            IOServiceGetMatchingServices(MAIN_PORT, matching, &mut iterator)
        };
        let Some(iterator) = Self::new(iterator).filter(|_| result == 0) else {
            return Vec::new();
        };
        // SAFETY: a valid iterator. Each entry is ours to release.
        std::iter::from_fn(|| Self::new(unsafe { IOIteratorNext(iterator.0) })).collect()
    }

    pub fn property<T: ConcreteType>(&self, key: &str) -> Option<CFRetained<T>> {
        let key = CFString::from_str(key);
        // SAFETY: a valid entry and key. A "Create" function hands over one reference.
        let value = unsafe { IORegistryEntryCreateCFProperty(self.0, &*key, std::ptr::null(), 0) };
        let value = NonNull::new(value.cast_mut())?;
        // SAFETY: a valid object, owned by us from here on.
        let value: CFRetained<CFType> = unsafe { CFRetained::from_raw(value) };
        value.downcast::<T>().ok()
    }

    pub fn number(&self, key: &str) -> Option<i64> {
        self.property::<CFNumber>(key)?.as_i64()
    }

    /// Text that the registry keeps as bytes ending in 0.
    pub fn text(&self, key: &str) -> Option<String> {
        let bytes = self.property::<CFData>(key)?.to_vec();
        let text = bytes.split(|&b| b == 0).next()?;
        String::from_utf8(text.to_vec()).ok().filter(|text| !text.trim().is_empty())
    }

    /// A dictionary of numbers, such as the `Statistics` of a disk.
    pub fn numbers(&self, key: &str) -> Option<CFRetained<CFDictionary<CFString, CFType>>> {
        let found = self.property::<CFDictionary>(key)?;
        // SAFETY: the registry uses strings for keys and objects for values.
        Some(unsafe { CFRetained::cast_unchecked(found) })
    }
}

/// A number in a dictionary of the registry.
pub fn number_in(dictionary: &CFDictionary<CFString, CFType>, key: &str) -> Option<i64> {
    dictionary.get(&CFString::from_str(key))?.downcast::<CFNumber>().ok()?.as_i64()
}
